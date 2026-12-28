package alr;

import android.media.AudioFormat;
import android.media.AudioRecord;
import android.media.MediaCodec;
import android.media.MediaFormat;
import android.media.MediaMuxer;
import android.os.Binder;
import android.os.IBinder;
import android.os.Parcel;
import android.os.ParcelFileDescriptor;
import android.util.Log;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;

/** Native IMediaRecorder, which android.media.MediaRecorder talks to: sound only, with AudioRecord, MediaCodec and
 *  MediaMuxer in the app's process. There is no camera, so a video source is refused.
 *  Not implemented: a next output file, MPEG-2 TS, AMR beside other sound.
 *
 *  Transaction codes and layouts: IMediaRecorder.cpp, IMediaRecorderClient.cpp of Android 16. */
final class Recorder extends Binder {
    private static final String TAG = "ALRMedia";
    private static final int RELEASE = 1, INIT = 2, CLOSE = 3, RESET = 6, STOP = 7, START = 8, PREPARE = 9, MAX_AMPLITUDE = 10,
            AUDIO_SOURCE = 12, OUTPUT_FORMAT = 13, AUDIO_ENCODER = 15, OUTPUT_FILE = 16, PARAMETERS = 20, LISTENER = 23,
            CLIENT_NAME = 24, PAUSE = 25, RESUME = 26, METRICS = 27, INPUT_DEVICE = 28, ROUTED_DEVICES = 29,
            DEVICE_CALLBACK = 30, ACTIVE_MICROPHONES = 31, PORT = 32, RTP_USAGE = 33, DIRECTION = 34, FIELD = 35,
            SET_PRIVATE = 36, GET_PRIVATE = 37;
    private static final int OK = 0, UNKNOWN_ERROR = 0x80000000, NOT_PERMITTED = -1, BAD_VALUE = -22, INVALID_OPERATION = -38;
    private static final int THREE_GPP = 1, MPEG_4 = 2, AMR_NB = 3, AMR_WB = 4, AAC_ADTS = 6, WEBM = 9, OGG = 11;
    private static final int[] AAC_RATES = {96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000};

    private IBinder listener;
    private int source, container, encoder, rate, channels, bitRate;
    private long mostMillis, mostBytes;
    private boolean secret;
    private ParcelFileDescriptor file;
    private Session session;

    @Override
    protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) {
        if (code > GET_PRIVATE || code == METRICS || reply == null) return false;
        data.enforceInterface("android.media.IMediaRecorder");
        int result = OK;
        try {
            synchronized (this) {
                switch (code) {
                    case INIT: case CLIENT_NAME: case INPUT_DEVICE: case DEVICE_CALLBACK: case DIRECTION: case FIELD: break;
                    case CLOSE: case RESET: case RELEASE: reset(); break;
                    case LISTENER: listener = data.readStrongBinder(); break;
                    case AUDIO_SOURCE:
                        source = data.readInt();
                        if (SystemStubs.permission("android.permission.RECORD_AUDIO", SystemStubs.pkg) != SystemStubs.GRANTED) result = NOT_PERMITTED;
                        break;
                    case OUTPUT_FORMAT: container = data.readInt(); break;
                    case AUDIO_ENCODER: encoder = data.readInt(); break;
                    case PARAMETERS: result = parameters(readString8(data)); break;
                    case OUTPUT_FILE:
                        if (file != null) file.close();
                        file = data.readFileDescriptor();
                        if (file == null) result = BAD_VALUE;
                        break;
                    case PREPARE:
                        if (file == null || session != null) { result = INVALID_OPERATION; break; }
                        session = new Session();
                        break;
                    case START: if (session == null) result = INVALID_OPERATION; else session.start(); break;
                    case PAUSE: if (session == null) result = INVALID_OPERATION; else session.pause(true); break;
                    case RESUME: if (session == null) result = INVALID_OPERATION; else session.pause(false); break;
                    case STOP: {
                        Session s = session;
                        boolean good = s != null && s.finish();
                        reset();
                        if (!good) result = UNKNOWN_ERROR; // nothing was recorded: the app is told, as on a phone
                        break;
                    }
                    case MAX_AMPLITUDE:
                        reply.writeInt(session == null ? 0 : session.peak());
                        break;
                    case SET_PRIVATE: secret = data.readInt() == 1; break;
                    case ROUTED_DEVICES: case ACTIVE_MICROPHONES: case PORT:
                        reply.writeInt(OK);
                        reply.writeInt(0); // none, or no id
                        return true;
                    case RTP_USAGE:
                        reply.writeInt(OK);
                        reply.writeLong(0);
                        return true;
                    case GET_PRIVATE:
                        reply.writeInt(OK);
                        reply.writeInt(secret ? 1 : 0);
                        return true;
                    default: result = INVALID_OPERATION; // video, a camera, a surface
                }
            }
        } catch (Exception e) {
            Log.w(TAG, "recorder: " + e, e);
            result = UNKNOWN_ERROR;
        }
        reply.writeInt(result);
        return true;
    }

    /** Parcel::writeString8: the length, then the bytes and a zero, padded to four. */
    private static String readString8(Parcel p) {
        int n = p.readInt();
        if (n < 0 || n > 4096) return "";
        StringBuilder s = new StringBuilder();
        for (int i = 0; i <= n; i += 4) {
            int word = p.readInt();
            for (int k = 0; k < 4 && i + k < n; k++) s.append((char) (word >> 8 * k & 0xff));
        }
        return s.toString();
    }

    private int parameters(String all) {
        for (String one : all.split(";")) {
            int at = one.indexOf('=');
            if (at < 0) continue;
            long value;
            try { value = Long.parseLong(one.substring(at + 1).trim()); } catch (NumberFormatException e) { continue; }
            switch (one.substring(0, at).trim()) {
                case "max-duration": mostMillis = value; break;
                case "max-filesize": mostBytes = value; break;
                case "audio-param-sampling-rate": if (value <= 0) return BAD_VALUE; rate = (int) value; break;
                case "audio-param-number-of-channels": if (value <= 0) return BAD_VALUE; channels = (int) value; break;
                case "audio-param-encoding-bitrate": if (value <= 0) return BAD_VALUE; bitRate = (int) value; break;
                default: // about video, or nothing that changes the sound
            }
        }
        return OK;
    }

    private void reset() throws IOException {
        Session s = session;
        session = null;
        if (s != null) s.finish();
        if (file != null) file.close();
        file = null;
        source = container = encoder = rate = channels = bitRate = 0;
        mostMillis = mostBytes = 0;
        secret = false;
    }

    private void tell(int what, int detail) {
        IBinder to = listener;
        if (to == null) return;
        Parcel p = Parcel.obtain();
        try {
            p.writeInterfaceToken("android.media.IMediaRecorderClient");
            p.writeInt(what);
            p.writeInt(detail);
            p.writeInt(0);
            to.transact(1, p, null, IBinder.FLAG_ONEWAY);
        } catch (Exception e) {
            Log.w(TAG, "recorder listener: " + e);
        } finally {
            p.recycle();
        }
    }

    /** From prepare() to stop(). */
    private final class Session implements Runnable {
        final MediaCodec codec;
        final AudioRecord record;
        final MediaMuxer muxer;
        final FileOutputStream raw;
        final int hz, count, layout = container;
        final long mostTime = mostMillis * 1000, mostSize = mostBytes;
        final MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
        final Thread thread = new Thread(this, "MediaRecorder");
        private volatile boolean stopping, paused;
        private boolean started, closed, ended, muxing;
        private int track, peak;
        private long frames, written, packets;

        Session() throws IOException {
            boolean aac = encoder >= 3 && encoder <= 5;
            if (layout == AAC_ADTS && !aac) throw new IOException("ADTS holds only AAC");
            int kind = layout == AMR_NB ? 1 : layout == AMR_WB ? 2 : encoder == 0 ? 1 : encoder;
            String mime;
            int wanted = rate, most = 2, bits = bitRate;
            switch (kind) {
                case 1: mime = MediaFormat.MIMETYPE_AUDIO_AMR_NB; wanted = 8000; most = 1; bits = 12200; break;
                case 2: mime = MediaFormat.MIMETYPE_AUDIO_AMR_WB; wanted = 16000; most = 1; bits = 23850; break;
                case 3: case 4: case 5: mime = MediaFormat.MIMETYPE_AUDIO_AAC; wanted = nearest(rate == 0 ? 44100 : rate); break;
                case 7: mime = MediaFormat.MIMETYPE_AUDIO_OPUS; wanted = 48000; break;
                default: throw new IOException("audio encoder " + kind + " is not there");
            }
            hz = wanted;
            count = Math.max(1, Math.min(channels, most));
            MediaFormat f = MediaFormat.createAudioFormat(mime, hz, count);
            // Unasked, Android uses the lowest rates of all; what a PC records deserves better.
            f.setInteger(MediaFormat.KEY_BIT_RATE, bits > 0 ? bits : (hz < 32000 ? 32000 : 64000) * count);
            if (kind == 3) f.setInteger(MediaFormat.KEY_AAC_PROFILE, 2 /* LC */);
            codec = MediaCodec.createEncoderByType(mime);
            AudioRecord r = null;
            MediaMuxer m = null;
            FileOutputStream o = null;
            boolean good = false;
            try {
                codec.configure(f, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE);
                int mask = count == 2 ? AudioFormat.CHANNEL_IN_STEREO : AudioFormat.CHANNEL_IN_MONO;
                r = new AudioRecord(source, hz, mask, AudioFormat.ENCODING_PCM_16BIT, hz / 5 * count * 2);
                if (r.getState() != AudioRecord.STATE_INITIALIZED) throw new IOException("no microphone");
                if (layout == AAC_ADTS || layout == AMR_NB || layout == AMR_WB) {
                    o = new FileOutputStream(file.getFileDescriptor());
                    if (layout != AAC_ADTS) put(o, (layout == AMR_NB ? "#!AMR\n" : "#!AMR-WB\n").getBytes());
                } else {
                    m = new MediaMuxer(file.getFileDescriptor(), container());
                }
                good = true;
            } finally {
                record = r;
                muxer = m;
                raw = o;
                if (!good) release();
            }
        }

        private int container() throws IOException {
            switch (layout) {
                case THREE_GPP: return MediaMuxer.OutputFormat.MUXER_OUTPUT_3GPP;
                case 0: case MPEG_4: return MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4;
                case WEBM: return MediaMuxer.OutputFormat.MUXER_OUTPUT_WEBM;
                case OGG: return MediaMuxer.OutputFormat.MUXER_OUTPUT_OGG;
                default: throw new IOException("output format " + layout + " is not there");
            }
        }

        private int nearest(int hz) {
            int best = 44100;
            for (int r : AAC_RATES) if (r <= 48000 && Math.abs(r - hz) < Math.abs(best - hz)) best = r;
            return best;
        }

        private void put(FileOutputStream to, byte[] bytes) throws IOException {
            to.write(bytes);
            written += bytes.length;
        }

        void start() throws IOException {
            if (started) return;
            record.startRecording();
            if (record.getRecordingState() != AudioRecord.RECORDSTATE_RECORDING) throw new IOException("the microphone did not start");
            codec.start();
            started = true;
            thread.start();
        }

        void pause(boolean on) {
            paused = on;
        }

        synchronized int peak() {
            int p = peak;
            peak = 0;
            return p;
        }

        /** Whether there is something in the file. */
        boolean finish() {
            stopping = true;
            if (!started) { release(); return false; }
            try { if (Thread.currentThread() != thread) thread.join(5000); } catch (InterruptedException e) { Thread.currentThread().interrupt(); }
            return packets > 0 && ended;
        }

        @Override
        public void run() {
            int because = 0;
            try {
                short[] sound = new short[hz / 50 * count];
                boolean listening = true;
                while (!stopping && because == 0) {
                    if (paused) {
                        if (listening) record.stop();
                        listening = false;
                        Thread.sleep(20);
                        continue;
                    }
                    if (!listening) record.startRecording();
                    listening = true;
                    int n = record.read(sound, 0, sound.length);
                    if (n < 0) throw new IOException("read " + n);
                    synchronized (this) { for (int i = 0; i < n; i++) peak = Math.max(peak, Math.abs(sound[i])); }
                    feed(sound, n, false);
                    drain(false);
                    if (mostTime > 0 && time() >= mostTime) because = 800; // MEDIA_RECORDER_INFO_MAX_DURATION_REACHED
                    else if (mostSize > 0 && written >= mostSize * 95 / 100) because = 801; // ..._MAX_FILESIZE_REACHED
                }
                record.stop();
                feed(sound, 0, true);
                drain(true);
                if (muxing) muxer.stop();
                ended = true;
            } catch (Exception e) {
                Log.w(TAG, "recording: " + e, e);
                tell(1 /* ERROR */, 1);
            } finally {
                release();
            }
            if (because != 0) tell(2 /* INFO */, because);
        }

        private long time() { return frames * 1000000 / hz; }

        private void feed(short[] sound, int n, boolean end) throws IOException {
            int at = 0;
            while (at < n || end) {
                int i = codec.dequeueInputBuffer(20000);
                if (i < 0) { drain(false); continue; }
                ByteBuffer to = codec.getInputBuffer(i);
                to.clear();
                int k = Math.min(n - at, to.remaining() / 2 / count * count);
                to.order(java.nio.ByteOrder.nativeOrder()).asShortBuffer().put(sound, at, k);
                codec.queueInputBuffer(i, 0, 2 * k, time(), end ? MediaCodec.BUFFER_FLAG_END_OF_STREAM : 0);
                at += k;
                frames += k / count;
                if (end) return;
            }
        }

        private void drain(boolean end) throws IOException {
            for (long until = System.nanoTime() + 2000000000L;;) {
                int i = codec.dequeueOutputBuffer(info, end ? 20000 : 0);
                if (i == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                    if (muxer != null) {
                        track = muxer.addTrack(codec.getOutputFormat());
                        muxer.start();
                        muxing = true;
                    }
                    continue;
                }
                if (i < 0) {
                    if (end && System.nanoTime() < until) continue;
                    return;
                }
                if (info.size > 0 && (info.flags & MediaCodec.BUFFER_FLAG_CODEC_CONFIG) == 0) {
                    ByteBuffer from = codec.getOutputBuffer(i);
                    from.position(info.offset).limit(info.offset + info.size);
                    if (raw == null) {
                        muxer.writeSampleData(track, from, info);
                        written += info.size;
                    } else {
                        byte[] bytes = new byte[info.size];
                        from.get(bytes);
                        if (layout == AAC_ADTS) put(raw, header(bytes.length + 7));
                        put(raw, bytes);
                    }
                    packets++;
                }
                codec.releaseOutputBuffer(i, false);
                if ((info.flags & MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) return;
            }
        }

        /** What goes before each AAC packet in an ADTS file. */
        private byte[] header(int size) {
            int index = 0;
            while (AAC_RATES[index] != hz) index++;
            return new byte[] {(byte) 0xff, (byte) 0xf1, (byte) (1 << 6 | index << 2 | count >> 2), (byte) ((count & 3) << 6 | size >> 11),
                    (byte) (size >> 3), (byte) ((size & 7) << 5 | 0x1f), (byte) 0xfc};
        }

        private void release() {
            if (closed) return;
            closed = true;
            for (AutoCloseable c : new AutoCloseable[] {
                    () -> { if (record != null) record.release(); }, codec::release, () -> { if (muxer != null) muxer.release(); }}) {
                try { c.close(); } catch (Exception e) { Log.w(TAG, "recorder: " + e); }
            }
        }
    }
}
