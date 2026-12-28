package alr;

import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioTrack;
import android.media.MediaCodec;
import android.media.MediaDataSource;
import android.media.MediaExtractor;
import android.media.MediaFormat;
import android.media.PlaybackParams;
import android.os.Binder;
import android.os.IBinder;
import android.os.Parcel;
import android.os.ParcelFileDescriptor;
import android.os.RemoteException;
import android.util.Log;
import android.view.Surface;
import java.io.ByteArrayOutputStream;
import java.io.FileDescriptor;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** Native IMediaPlayerService ("media.player"), which android.media.MediaPlayer talks to. Android's own
 *  server needs an audioserver; this one plays with MediaExtractor, MediaCodec and AudioTrack in the
 *  app's process. MediaMetadataRetriever needs no sound: Android's server answers that, started when
 *  first asked for. Recorder.java records. Not implemented: DRM, subtitles, volume shapers.
 *
 *  Transaction codes and layouts: IMediaPlayerService.cpp, IMediaPlayer.h/.cpp, IMediaPlayerClient.cpp. */
final class Players extends Binder {
    private static final String TAG = "ALRMedia";
    private static final int CREATE = 1, CREATE_RECORDER = 2, CREATE_RETRIEVER = 3, LAST = 7;
    private static final int OK = 0, UNKNOWN_ERROR = 0x80000000, INVALID_OPERATION = -38, BAD_VALUE = -22;

    @Override
    protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
        if (code > LAST) return super.onTransact(code, data, reply, flags);
        IBinder result = null; // for remote display and codec list: "not available"
        if (code == CREATE) {
            data.enforceInterface("android.media.IMediaPlayerService");
            result = new Player(data.readStrongBinder());
        } else if (code == CREATE_RECORDER) {
            data.enforceInterface("android.media.IMediaPlayerService");
            result = new Recorder();
        } else if (code == CREATE_RETRIEVER) {
            result = retriever();
        }
        if (reply != null) reply.writeStrongBinder(result);
        return true;
    }

    // ---- MediaMetadataRetriever ----

    private static IBinder server;

    private IBinder retriever() {
        Parcel data = Parcel.obtain(), reply = Parcel.obtain();
        try {
            IBinder s = server();
            if (s == null) return null;
            data.writeInterfaceToken("android.media.IMediaPlayerService");
            s.transact(CREATE_RETRIEVER, data, reply, 0);
            return reply.readStrongBinder();
        } catch (Exception e) {
            Log.w(TAG, "no metadata retriever: " + e);
            return null;
        } finally {
            data.recycle();
            reply.recycle();
        }
    }

    /** Android's mediaserver. It registers itself under the names of our services, which then go back. */
    private IBinder server() throws Exception {
        synchronized (Players.class) {
            if (server != null && server.isBinderAlive()) return server;
            Class<?> sm = Class.forName("android.os.ServiceManager");
            // Ask the service manager itself: ServiceManager.checkService() remembers ours.
            Object manager = Class.forName("android.os.IServiceManager$Stub").getMethod("asInterface", IBinder.class).invoke(null,
                    Class.forName("com.android.internal.os.BinderInternal").getMethod("getContextObject").invoke(null));
            java.lang.reflect.Method check = Class.forName("android.os.IServiceManager").getMethod("checkService", String.class);
            java.lang.reflect.Method add = sm.getMethod("addService", String.class, IBinder.class);
            IBinder resources = (IBinder) check.invoke(manager, "media.resource_manager");
            ProcessBuilder pb = new ProcessBuilder("/system/bin/mediaserver").inheritIO();
            Process p = pb.start();
            IBinder found = null, theirs = null;
            for (int i = 0; i < 300 && p.isAlive() && (found == null || theirs == null); i++) {
                Thread.sleep(10);
                IBinder b = (IBinder) check.invoke(manager, "media.player");
                if (b != null && b != this) found = b;
                b = (IBinder) check.invoke(manager, "media.resource_manager");
                if (b != null && b != resources) theirs = b;
            }
            add.invoke(null, "media.player", this);
            if (resources != null) add.invoke(null, "media.resource_manager", resources);
            if (found == null) {
                p.destroy();
                Log.w(TAG, "mediaserver did not start");
            }
            return server = found;
        }
    }

    // ---- MediaPlayer ----

    private static final int PREPARED = 1, COMPLETE = 2, BUFFERING = 3, SEEK_DONE = 4, VIDEO_SIZE = 5, STARTED = 6,
            PAUSED = 7, ERROR = 100, INFO = 200;
    private static final int INFO_AS_NEXT = 2, INFO_FIRST_FRAME = 3, INFO_NO_AUDIO = 804, INFO_NO_VIDEO = 805;
    private static final int ERROR_IO = -1004, ERROR_UNSUPPORTED = -1010;
    private static final int SEEK_CLOSEST = 3;
    private static final int TYPE_VIDEO = 1, TYPE_AUDIO = 2;

    private static final class Sample {
        ByteBuffer bytes;
        long time;
    }

    /** One stream of the file and its decoder. */
    private static final class Track {
        final int index;
        final MediaFormat format;
        final String mime;
        final ArrayDeque<Sample> queue = new ArrayDeque<>();
        final MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
        MediaCodec codec;
        int held = -1; // a decoded buffer that is not out yet
        boolean fed, done; // the end went in; came out

        Track(int index, MediaFormat format) {
            this.index = index;
            this.format = format;
            mime = format.getString(MediaFormat.KEY_MIME);
        }

        boolean active() { return codec != null; }

        void release() {
            queue.clear();
            held = -1;
            if (codec != null) try { codec.release(); } catch (RuntimeException ignored) {}
            codec = null;
        }
    }

    private static final class Player extends Binder implements Runnable {
        private final IBinder client;
        private final ArrayDeque<Runnable> todo = new ArrayDeque<>();
        private Thread thread;
        private boolean dead;

        // Written by callers and read by the player's thread, or the other way round.
        private volatile boolean playing, looping;
        private volatile int seeks; // asked for and not done
        private volatile long position, duration = -1; // us
        private volatile float left = 1, right = 1, speed = 1, pitch = 1, asked = 1; // asked: the speed that `speed` will get
        private volatile Player next;
        private volatile List<MediaFormat> formats = new ArrayList<>();
        private volatile int audioIndex = -1, videoIndex = -1;

        // The player's thread only.
        private Source source;
        private MediaExtractor extractor;
        private Track audio, video;
        private Surface surface;
        private AudioTrack out;
        private boolean sourceEnd, running, complete, wantFrame, shown, played;
        private long skipTo = Long.MIN_VALUE; // decoded output before this time is dropped
        // Media time `anchor` was at output frame `anchorFrame`, or (no sound) at System.nanoTime() `anchorNano`.
        private boolean audioClock;
        private long anchor, anchorFrame, anchorNano, written, silentAt, lastShown;
        private int rate, frameBytes;

        Player(IBinder client) { this.client = client; }

        interface Source { void open(MediaExtractor e) throws IOException; default void close() {} }

        @Override
        protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
            if (code > LAST_CALL_TRANSACTION) return super.onTransact(code, data, reply, flags);
            data.enforceInterface("android.media.IMediaPlayer");
            int status = OK;
            switch (code) {
                case 1: // disconnect
                case 21: // reset: the client drops the player after it
                    playing = false;
                    synchronized (todo) { dead = true; todo.notifyAll(); if (thread == null) closeSource(); }
                    break;
                case 2: { // setDataSource(url)
                    if (data.readInt() != 0) data.readStrongBinder(); // MediaExtractor brings its own HTTP service
                    String url = cString(data);
                    Map<String, String> headers = new HashMap<>();
                    for (int n = data.readInt(); n > 0; n--) { String k = string8(data); headers.put(k, string8(data)); }
                    source = e -> e.setDataSource(url, headers);
                    break;
                }
                case 3: { // setDataSource(fd)
                    ParcelFileDescriptor fd = data.readFileDescriptor();
                    long offset = data.readLong(), length = data.readLong();
                    if (fd == null) { status = BAD_VALUE; break; }
                    source = new Source() {
                        public void open(MediaExtractor e) throws IOException { e.setDataSource(fd.getFileDescriptor(), offset, length); }
                        public void close() { try { fd.close(); } catch (IOException ignored) {} }
                    };
                    break;
                }
                case 5: { // setDataSource(callback)
                    IBinder b = data.readStrongBinder();
                    if (b == null) { status = BAD_VALUE; break; }
                    RemoteSource remote = new RemoteSource(b);
                    source = new Source() {
                        public void open(MediaExtractor e) throws IOException { e.setDataSource(remote); }
                        public void close() { remote.close(); }
                    };
                    break;
                }
                case 7: case 23: case 27: case 29: case 30: case 32: case 41: case 43:
                    break; // buffering, stream type, metadata filter, effects, attributes, output device: accepted
                case 8: reply.writeInt(OK); reply.writeInt(0); reply.writeInt(0); return true; // buffering settings
                case 9: post(this::prepare); break;
                case 10: play(); break;
                case 11: // stop
                case 17: // pause
                    playing = false;
                    post(() -> { halt(); say(PAUSED, 0, 0); });
                    break;
                case 12: reply.writeInt(playing ? 1 : 0); reply.writeInt(OK); return true;
                case 13: { // setPlaybackSettings
                    float s = data.readFloat(), p = data.readFloat();
                    if (s == 0) {
                        playing = false;
                        post(this::halt);
                    } else {
                        asked = s;
                        post(() -> { long at = clock(); speed = s; pitch = p; setSpeed(); if (!audioClock) setClock(at); });
                        play();
                    }
                    break;
                }
                case 14:
                    reply.writeInt(OK);
                    reply.writeFloat(playing ? asked : 0); reply.writeFloat(pitch); reply.writeInt(0); reply.writeInt(0);
                    return true;
                case 15: break; // setSyncSettings
                case 16: reply.writeInt(OK); reply.writeInt(0); reply.writeInt(0); reply.writeFloat(0); reply.writeFloat(-1); return true;
                case 18: { // seekTo
                    long to = Math.max(0, data.readInt()) * 1000L;
                    int mode = data.readInt();
                    synchronized (todo) { seeks++; position = duration > 0 ? Math.min(to, duration) : to; }
                    post(() -> {
                        try { seek(to, mode); } finally { synchronized (todo) { seeks--; } }
                        say(SEEK_DONE, 0, 0);
                    });
                    break;
                }
                case 19: reply.writeInt((int) (position / 1000)); reply.writeInt(OK); return true;
                case 20: {
                    long d = duration;
                    reply.writeInt(d < 0 ? -1 : (int) (d / 1000)); reply.writeInt(d < 0 ? UNKNOWN_ERROR : OK);
                    return true;
                }
                case 24: looping = data.readInt() != 0; break;
                case 25: left = data.readFloat(); right = data.readFloat(); post(this::setVolume); break;
                case 26: return invoke(data, reply);
                case 31: { // setVideoSurfaceTexture
                    Surface s = surface(data.readStrongBinder());
                    post(() -> setSurface(s));
                    break;
                }
                case 33: return true; // getParameter: empty
                case 36: { // setNextPlayer
                    IBinder b = data.readStrongBinder();
                    next = b instanceof Player ? (Player) b : null;
                    break;
                }
                case 37: break; // volume shaper: accepted, the volume stays as it is
                default: status = INVALID_OPERATION;
            }
            if (reply != null) reply.writeInt(status);
            return true;
        }

        /** The requests of MediaPlayer.invoke(). False makes the caller throw. */
        private boolean invoke(Parcel data, Parcel reply) {
            switch (data.readInt()) {
                case 1: { // track info
                    List<MediaFormat> all = formats;
                    reply.writeInt(all.size());
                    for (MediaFormat f : all) {
                        String mime = f.getString(MediaFormat.KEY_MIME), lang = f.getString(MediaFormat.KEY_LANGUAGE);
                        int type = mime.startsWith("audio/") ? TYPE_AUDIO : mime.startsWith("video/") ? TYPE_VIDEO : 0;
                        reply.writeInt(2);
                        reply.writeInt(type);
                        reply.writeString(mime);
                        reply.writeString(lang == null ? "und" : lang);
                        if (type == TYPE_AUDIO) reply.writeInt(0); // no haptic channels
                    }
                    return true;
                }
                case 4: { // select track
                    int i = data.readInt();
                    List<MediaFormat> all = formats;
                    if (i < 0 || i >= all.size() || !all.get(i).getString(MediaFormat.KEY_MIME).startsWith("audio/")) return i == videoIndex;
                    audioIndex = i;
                    post(() -> selectAudio(i));
                    return true;
                }
                case 6: case 8: return true; // video scaling mode, player id
                case 7: { // selected track
                    int type = data.readInt();
                    reply.writeInt(type == TYPE_AUDIO ? audioIndex : type == TYPE_VIDEO ? videoIndex : -1);
                    return true;
                }
                default: return false;
            }
        }

        private void play() {
            playing = true;
            post(() -> {
                if (complete) seek(0, 0);
                if (!running && silentAt != 0) silentAt += System.nanoTime(); // see halt()
                running = true;
                setClock(position);
                if (out != null && silentAt == 0) out.play();
                say(STARTED, 0, 0);
            });
        }

        private void post(Runnable r) {
            synchronized (todo) {
                if (dead) return;
                todo.add(r);
                todo.notifyAll();
                if (thread == null) {
                    thread = new Thread(this, "MediaPlayer");
                    thread.start();
                }
            }
        }

        /** Tell the app. Never with a lock held: its answer can be a call from the same thread. */
        private void say(int what, int a, int b) {
            Parcel p = Parcel.obtain();
            try {
                p.writeInterfaceToken("android.media.IMediaPlayerClient");
                p.writeInt(what); p.writeInt(a); p.writeInt(b);
                client.transact(FIRST_CALL_TRANSACTION, p, null, FLAG_ONEWAY);
            } catch (RemoteException e) {
                Log.w(TAG, "client is gone: " + e);
            } finally {
                p.recycle();
            }
        }

        @Override
        public void run() {
            long wait = 0;
            while (true) {
                Runnable r;
                synchronized (todo) {
                    try {
                        if (todo.isEmpty() && !dead) {
                            if (!running && !wantFrame) todo.wait(); else if (wait > 0) todo.wait(wait);
                        }
                    } catch (InterruptedException ignored) {}
                    if (dead) break;
                    r = todo.poll();
                }
                try {
                    if (r != null) r.run(); else if (running || wantFrame) wait = step();
                } catch (Exception e) {
                    fail(e instanceof IOException ? ERROR_IO : UNKNOWN_ERROR, e);
                }
            }
            close();
            closeSource();
        }

        private void fail(int why, Exception e) {
            Log.w(TAG, "playback failed", e);
            playing = running = wantFrame = false;
            close();
            say(ERROR, why == ERROR_IO || why == ERROR_UNSUPPORTED ? 1 : 100, why);
        }

        private void closeSource() { if (source != null) source.close(); source = null; }

        private void close() {
            if (audio != null) audio.release();
            if (video != null) video.release();
            audio = video = null;
            if (out != null) out.release();
            out = null;
            if (extractor != null) extractor.release();
            extractor = null;
        }

        // ---- Everything below runs on the player's thread. ----

        private void prepare() {
            if (extractor != null) { // after stop()
                seek(0, 0);
                say(PREPARED, 0, 0);
                return;
            }
            try {
                if (source == null) throw new IOException("no data source");
                extractor = new MediaExtractor();
                source.open(extractor);
            } catch (IOException | RuntimeException e) {
                fail(ERROR_IO, e);
                return;
            }
            List<MediaFormat> all = new ArrayList<>();
            long longest = -1;
            for (int i = 0; i < extractor.getTrackCount(); i++) {
                MediaFormat f = extractor.getTrackFormat(i);
                all.add(f);
                if (f.containsKey(MediaFormat.KEY_DURATION)) longest = Math.max(longest, f.getLong(MediaFormat.KEY_DURATION));
                String mime = f.getString(MediaFormat.KEY_MIME);
                if (audio == null && mime.startsWith("audio/")) audio = new Track(i, f);
                if (video == null && mime.startsWith("video/")) video = new Track(i, f);
            }
            boolean hadAudio = audio != null;
            if (hadAudio && !open(audio, null)) audio = null;
            if (audio == null && video == null) {
                fail(ERROR_UNSUPPORTED, new IOException("nothing playable in the file"));
                return;
            }
            formats = all;
            duration = longest;
            audioIndex = audio == null ? -1 : audio.index;
            videoIndex = video == null ? -1 : video.index;
            if (audio != null) extractor.selectTrack(audio.index);
            if (video != null) {
                extractor.selectTrack(video.index);
                int w = video.format.getInteger(MediaFormat.KEY_WIDTH), h = video.format.getInteger(MediaFormat.KEY_HEIGHT);
                int turned = video.format.getInteger(MediaFormat.KEY_ROTATION, 0) % 180;
                say(VIDEO_SIZE, turned == 0 ? w : h, turned == 0 ? h : w);
                if (surface != null) openVideo();
            }
            if (hadAudio && audio == null) say(INFO, INFO_NO_AUDIO, 0);
            setClock(0);
            say(BUFFERING, 100, 0);
            say(PREPARED, 0, 0);
        }

        private boolean open(Track t, Surface to) {
            try {
                t.codec = MediaCodec.createDecoderByType(t.mime);
                t.codec.configure(t.format, to, null, 0);
                t.codec.start();
                return true;
            } catch (IOException | RuntimeException e) {
                Log.w(TAG, "no decoder for " + t.mime + ": " + e);
                t.release();
                return false;
            }
        }

        private void openVideo() {
            if (!open(video, surface)) say(INFO, INFO_NO_VIDEO, 0);
            video.fed = video.done = false;
            shown = false;
        }

        private void setSurface(Surface s) {
            Surface old = surface;
            surface = s;
            if (video != null) {
                boolean moved = false;
                if (s != null && video.active()) {
                    try { video.codec.setOutputSurface(s); moved = true; } catch (RuntimeException e) { Log.i(TAG, "new decoder for the new surface: " + e); }
                }
                if (!moved) {
                    video.release();
                    if (s != null) {
                        openVideo();
                        // A decoder starts at a key frame. Sound goes on where it was.
                        if (video.active() && (position > 0 || running)) seek(running ? clock() : position, SEEK_CLOSEST);
                    }
                }
            }
            if (old != null) old.release();
        }

        private void selectAudio(int i) {
            if (extractor == null || audio != null && audio.index == i) return;
            long at = clock();
            if (audio != null) { extractor.unselectTrack(audio.index); audio.release(); }
            if (out != null) { out.release(); out = null; }
            audio = new Track(i, formats.get(i));
            if (open(audio, null)) extractor.selectTrack(i);
            else { audio = null; say(INFO, INFO_NO_AUDIO, 0); }
            seek(at, SEEK_CLOSEST);
        }

        private void halt() {
            if (!running) return;
            long at = clock();
            running = false;
            if (out != null) out.pause();
            if (silentAt != 0) silentAt = Math.max(1, silentAt - System.nanoTime()); // what is left to play
            if (!audioClock) setClock(at);
            if (seeks == 0) position = at;
        }

        private void seek(long to, int mode) {
            if (extractor == null) return;
            if (duration > 0) to = Math.min(to, duration);
            extractor.seekTo(to, mode == SEEK_CLOSEST ? MediaExtractor.SEEK_TO_PREVIOUS_SYNC : mode);
            boolean pictures = video != null && video.active();
            long found = extractor.getSampleTime();
            // Without pictures every place is as good as a key frame: go exactly there.
            if (pictures && mode != SEEK_CLOSEST && found >= 0) to = found;
            skipTo = to;
            sourceEnd = complete = false;
            for (Track t : new Track[] {audio, video}) {
                if (t == null) continue;
                t.queue.clear();
                t.held = -1;
                t.fed = t.done = false;
                if (t.active()) t.codec.flush();
            }
            if (out != null) {
                out.pause();
                out.flush();
                written = head();
                if (running) out.play();
            }
            silentAt = 0;
            setClock(to);
            position = to;
            wantFrame = pictures;
        }

        /** Count from `at` by the system's clock, until sound comes. */
        private void setClock(long at) {
            if (audioClock && silentAt == 0 && out != null && written > head()) return; // sound goes on
            audioClock = false;
            anchor = at;
            anchorNano = System.nanoTime();
        }

        private long head() { return out.getPlaybackHeadPosition() & 0xffffffffL; }

        /** The media time that is playing now. */
        private long clock() {
            if (audioClock) return anchor + (head() - anchorFrame) * 1000000 / rate;
            // Sound is coming: its first buffer sets the time.
            if (!running || audio != null && audio.active() && !audio.done) return anchor;
            return anchor + (long) ((System.nanoTime() - anchorNano) / 1000 * speed);
        }

        private void setVolume() { if (out != null) out.setStereoVolume(left, right); }

        private void setSpeed() {
            if (out != null) out.setPlaybackParams(new PlaybackParams().setSpeed(speed).setPitch(pitch));
        }

        /** Read, decode and put out what is due. Returns how many ms there is nothing to do. */
        private long step() throws IOException {
            read();
            long wait = 10;
            if (audio != null && audio.active()) {
                feed(audio);
                if (running) sound();
            }
            if (video != null && video.active()) {
                feed(video);
                wait = Math.min(wait, picture());
            }
            if (!running) return wait;
            long now = clock();
            if (seeks == 0) position = Math.max(0, now); // a stream's duration is an estimate
            boolean silent = audio == null || !audio.active(), blind = video == null || !video.active();
            boolean end = (silent || audio.done && silentAt != 0 && System.nanoTime() >= silentAt) && (blind || video.done);
            if (silent && blind) end = duration <= 0 || now >= duration;
            if (end) finish();
            return wait;
        }

        private void finish() {
            if (looping) {
                if (!played) { // it would go round for ever
                    fail(ERROR_IO, new IOException("the file gives nothing to play"));
                    return;
                }
                played = false;
                seek(0, 0);
                return;
            }
            running = playing = false;
            complete = true;
            position = Math.max(position, duration);
            Player n = next;
            if (n != null) {
                next = null;
                n.play();
                n.say(INFO, INFO_AS_NEXT, 0);
            }
            say(COMPLETE, 0, 0);
        }

        /** Keep some samples of both tracks ready. One track can be far behind the other in the file, so
         *  the full one goes on reading, up to a limit. */
        private void read() {
            int bytes = 0;
            for (Track t : new Track[] {audio, video}) if (t != null) for (Sample s : t.queue) bytes += s.bytes.capacity();
            while (!sourceEnd && bytes < 32 << 20 && (hungry(audio) || hungry(video))) {
                int i = extractor.getSampleTrackIndex();
                long size = i < 0 ? -1 : extractor.getSampleSize();
                if (size < 0) { sourceEnd = true; break; }
                Track t = audio != null && i == audio.index ? audio : video;
                if (t != null && t.active() && t.index == i) {
                    Sample s = new Sample();
                    s.bytes = ByteBuffer.allocate((int) size);
                    extractor.readSampleData(s.bytes, 0);
                    s.time = extractor.getSampleTime();
                    t.queue.add(s);
                    bytes += (int) size;
                }
                if (!extractor.advance()) sourceEnd = true;
            }
        }

        private static boolean hungry(Track t) { return t != null && t.active() && t.queue.size() < 4; }

        private void feed(Track t) {
            while (!t.fed && (!t.queue.isEmpty() || sourceEnd)) {
                int i = t.codec.dequeueInputBuffer(0);
                if (i < 0) return;
                Sample s = t.queue.poll();
                if (s == null) {
                    t.codec.queueInputBuffer(i, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM);
                    t.fed = true;
                    return;
                }
                ByteBuffer to = t.codec.getInputBuffer(i);
                if (s.bytes.capacity() > to.capacity()) {
                    Log.w(TAG, "dropped a sample of " + s.bytes.capacity() + " bytes: larger than the decoder takes");
                    t.codec.queueInputBuffer(i, 0, 0, s.time, 0);
                    continue;
                }
                s.bytes.clear();
                to.clear();
                to.put(s.bytes);
                t.codec.queueInputBuffer(i, 0, s.bytes.capacity(), s.time, 0);
            }
        }

        private void sound() {
            while (!audio.done) {
                if (audio.held < 0) {
                    int i = audio.codec.dequeueOutputBuffer(audio.info, 0);
                    if (i == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) { openOutput(audio.codec.getOutputFormat()); continue; }
                    if (i < 0) return;
                    audio.held = i;
                    if (out == null) openOutput(audio.codec.getOutputFormat());
                    ByteBuffer b = audio.codec.getOutputBuffer(i);
                    // The part before the place that was asked for.
                    if (b != null && audio.info.size > 0 && audio.info.presentationTimeUs < skipTo) {
                        long skip = (skipTo - audio.info.presentationTimeUs) * rate / 1000000 * frameBytes;
                        int n = (int) Math.min(skip, audio.info.size);
                        audio.info.offset += n;
                        audio.info.size -= n;
                        audio.info.presentationTimeUs = n == skip ? skipTo : audio.info.presentationTimeUs;
                    }
                }
                if (audio.info.size > 0) {
                    ByteBuffer b = audio.codec.getOutputBuffer(audio.held);
                    b.limit(audio.info.offset + audio.info.size).position(audio.info.offset);
                    if (!audioClock) {
                        audioClock = true;
                        anchor = audio.info.presentationTimeUs;
                        anchorFrame = written;
                    }
                    int n = out.write(b, audio.info.size, AudioTrack.WRITE_NON_BLOCKING);
                    if (n < 0) throw new IllegalStateException("AudioTrack.write: " + n);
                    written += n / frameBytes;
                    if (n > 0) played = true;
                    audio.info.offset += n;
                    audio.info.size -= n;
                    if (audio.info.size > 0) return; // full
                }
                audio.codec.releaseOutputBuffer(audio.held, false);
                audio.held = -1;
                if ((audio.info.flags & MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) {
                    // The rest plays by itself; from here on the system's clock counts.
                    long now = clock(), left = out == null ? 0 : Math.max(0, written - head());
                    audio.done = true;
                    silentAt = System.nanoTime() + (left == 0 ? 0 : (long) (left * 1e9 / rate / speed));
                    if (out != null) out.stop();
                    audioClock = false;
                    anchor = now;
                    anchorNano = System.nanoTime();
                }
            }
        }

        private void openOutput(MediaFormat f) {
            int channels = f.getInteger(MediaFormat.KEY_CHANNEL_COUNT), hz = f.getInteger(MediaFormat.KEY_SAMPLE_RATE);
            int encoding = f.getInteger(MediaFormat.KEY_PCM_ENCODING, AudioFormat.ENCODING_PCM_16BIT);
            int bytes = channels * (encoding == AudioFormat.ENCODING_PCM_8BIT ? 1 : encoding == AudioFormat.ENCODING_PCM_16BIT ? 2
                    : encoding == AudioFormat.ENCODING_PCM_24BIT_PACKED ? 3 : 4);
            if (out != null) {
                if (out.getSampleRate() == hz && out.getChannelCount() == channels && out.getAudioFormat() == encoding) return;
                long at = clock();
                out.release();
                audioClock = false;
                setClock(at);
            }
            int mask = channels == 1 ? AudioFormat.CHANNEL_OUT_MONO : channels == 2 ? AudioFormat.CHANNEL_OUT_STEREO
                    : channels == 4 ? AudioFormat.CHANNEL_OUT_QUAD : channels == 6 ? AudioFormat.CHANNEL_OUT_5POINT1
                    : channels == 8 ? AudioFormat.CHANNEL_OUT_7POINT1_SURROUND : (1 << channels) - 1 << 2;
            int size = Math.max(AudioTrack.getMinBufferSize(hz, mask, encoding), hz / 5 * bytes);
            out = new AudioTrack.Builder()
                    .setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build())
                    .setAudioFormat(new AudioFormat.Builder().setSampleRate(hz).setChannelMask(mask).setEncoding(encoding).build())
                    .setBufferSizeInBytes(size).setTransferMode(AudioTrack.MODE_STREAM).build();
            rate = hz;
            frameBytes = bytes;
            written = 0;
            setVolume();
            if (speed != 1 || pitch != 1) setSpeed();
            if (running) out.play();
        }

        /** Show the frame that is due, or the first one while paused. Returns ms until the next. */
        private long picture() {
            while (!video.done) {
                if (video.held < 0) {
                    int i = video.codec.dequeueOutputBuffer(video.info, 0);
                    if (i == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) continue;
                    if (i < 0) return 5;
                    boolean end = (video.info.flags & MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0;
                    if (video.info.size == 0 || video.info.presentationTimeUs < skipTo && !end) {
                        video.codec.releaseOutputBuffer(i, false);
                        if (end) video.done = true;
                        continue;
                    }
                    video.held = i;
                }
                boolean show = wantFrame;
                if (!show) {
                    if (!running) return 10;
                    long early = video.info.presentationTimeUs - clock();
                    if (early > 3000) return Math.max(1, (long) (early / 1000 / speed));
                    // Behind: skip frames, but never show nothing for long.
                    show = early > -60000 || System.nanoTime() - lastShown > 200000000L;
                }
                video.codec.releaseOutputBuffer(video.held, show);
                video.held = -1;
                if ((video.info.flags & MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) video.done = true;
                if (show) {
                    lastShown = System.nanoTime();
                    played = true;
                    wantFrame = false;
                    if (!shown) { shown = true; say(INFO, INFO_FIRST_FRAME, 0); }
                }
            }
            wantFrame = false;
            return 10;
        }
    }

    /** An app's MediaDataSource, which its MediaPlayer hands over as a native IDataSource: each read
     *  lands in memory both sides share. */
    private static final class RemoteSource extends MediaDataSource {
        private static final String NAME = "android.media.IDataSource";
        private final IBinder remote;
        private FileDescriptor memory;
        private ParcelFileDescriptor holder;
        private long start, room;

        RemoteSource(IBinder remote) { this.remote = remote; }

        private Parcel call(IBinder to, String name, int code, long... args) throws IOException {
            Parcel data = Parcel.obtain(), reply = Parcel.obtain();
            try {
                data.writeInterfaceToken(name);
                for (long a : args) data.writeLong(a);
                if (!to.transact(code, data, reply, 0)) throw new IOException(name + " refused call " + code);
                return reply;
            } catch (RemoteException e) {
                throw new IOException(e);
            } finally {
                data.recycle();
            }
        }

        private void map() throws IOException {
            IBinder part = call(remote, NAME, 1).readStrongBinder();
            if (part == null) throw new IOException("the data source has no memory");
            Parcel p = call(part, "android.utils.IMemory", 1);
            IBinder heap = p.readStrongBinder();
            start = p.readLong();
            room = p.readLong();
            p = call(heap, "android.utils.IMemoryHeap", 1);
            holder = p.readFileDescriptor();
            p.readLong();
            start += p.readLong();
            memory = holder.getFileDescriptor();
        }

        @Override
        public synchronized int readAt(long position, byte[] buffer, int offset, int size) throws IOException {
            if (memory == null) map();
            int got = 0;
            while (got < size) {
                long n = call(remote, NAME, 2, position + got, Math.min(room, size - got)).readLong();
                if (n < 0 && got == 0 && n != -1011) throw new IOException("the data source failed: " + n);
                if (n <= 0) break;
                try {
                    for (int done = 0; done < n; ) {
                        int r = android.system.Os.pread(memory, buffer, offset + got + done, (int) n - done, start + done);
                        if (r <= 0) throw new IOException("short read");
                        done += r;
                    }
                } catch (android.system.ErrnoException e) {
                    throw new IOException(e);
                }
                got += n;
            }
            return got == 0 && size > 0 ? -1 : got;
        }

        @Override
        public long getSize() throws IOException {
            Parcel p = call(remote, NAME, 3);
            return p.readInt() == 0 ? p.readLong() : -1;
        }

        @Override
        public synchronized void close() {
            try {
                call(remote, NAME, 4);
                if (holder != null) holder.close();
            } catch (IOException ignored) {}
            holder = null;
            memory = null;
        }
    }

    // ---- What Parcel does not read in Java ----

    private static Surface surface(IBinder producer) {
        if (producer == null) return null;
        Parcel p = Parcel.obtain();
        try {
            p.writeString("MediaPlayer");
            p.writeInt(0); // not single-buffered
            p.writeInt(0x62717565); // IGraphicBufferProducer::USE_BUFFER_QUEUE
            p.writeStrongBinder(producer);
            p.writeStrongBinder(null); // no SurfaceControl
            p.setDataPosition(0);
            return Surface.CREATOR.createFromParcel(p);
        } finally {
            p.recycle();
        }
    }

    /** writeCString: bytes up to a zero, filled up to 4. */
    private static String cString(Parcel p) {
        ByteArrayOutputStream o = new ByteArrayOutputStream();
        while (p.dataAvail() >= 4) {
            int w = p.readInt();
            for (int i = 0; i < 4; i++, w >>>= 8) {
                if ((w & 255) == 0) return new String(o.toByteArray(), StandardCharsets.UTF_8);
                o.write(w);
            }
        }
        throw new IllegalArgumentException("unterminated string");
    }

    /** writeString8: length, bytes, a zero, filled up to 4. */
    private static String string8(Parcel p) {
        int n = p.readInt();
        if (n < 0) return null;
        if (n > p.dataAvail()) throw new IllegalArgumentException("string too long");
        byte[] b = new byte[n];
        for (int i = 0; i <= n; i += 4) {
            int w = p.readInt();
            for (int j = i; j < i + 4; j++, w >>>= 8) if (j < n) b[j] = (byte) w;
        }
        return new String(b, StandardCharsets.UTF_8);
    }
}
