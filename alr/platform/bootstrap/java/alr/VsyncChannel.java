package alr;

import android.os.Binder;
import android.os.Handler;
import android.os.Parcel;
import android.os.ParcelFileDescriptor;
import android.os.RemoteException;
import android.system.Os;
import android.system.OsConstants;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** IDisplayEventConnection: display refresh events for native code (AChoreographer, HWUI's
 *  RenderThread), which SurfaceFlinger sends over a socket on a device. */
final class VsyncChannel extends Binder {
    private static final String IFACE = "android.gui.IDisplayEventConnection";
    // DisplayEventReceiver::Event of Android 16: type, display id, timestamp, then the vsync data.
    private static final int EVENT_BYTES = 224, VSYNC = 0x7673796e, TIMELINES = 7;
    private static Handler clock;

    private final long period;
    private final ParcelFileDescriptor[] sockets; // [0]: receiving end, [1]: sending end
    private boolean pending;                      // guarded by this
    private int rate, count;                      // guarded by this

    VsyncChannel(long period) throws java.io.IOException {
        attachInterface(null, IFACE);
        this.period = period;
        sockets = ParcelFileDescriptor.createReliableSocketPair(); // keeps message boundaries
        try { // readers drain it until it is empty
            Os.fcntlInt(sockets[0].getFileDescriptor(), OsConstants.F_SETFL, OsConstants.O_RDWR | OsConstants.O_NONBLOCK);
        } catch (android.system.ErrnoException e) { throw new java.io.IOException(e); }
        synchronized (VsyncChannel.class) {
            if (clock == null) {
                // Not a HandlerThread: that sets its priority, which Linux refuses when ALR runs under nice.
                java.util.concurrent.SynchronousQueue<Handler> made = new java.util.concurrent.SynchronousQueue<>();
                Thread t = new Thread(() -> {
                    android.os.Looper.prepare();
                    try { made.put(new Handler(android.os.Looper.myLooper())); } catch (InterruptedException e) { return; }
                    android.os.Looper.loop();
                }, "alr-vsync");
                t.setDaemon(true);
                t.start();
                try { clock = made.take(); } catch (InterruptedException e) { throw new java.io.IOException(e); }
            }
        }
    }

    private long next(long now) { return now - now % period + period; }

    private synchronized void schedule() {
        if (pending) return;
        pending = true;
        long now = System.nanoTime();
        clock.postDelayed(this::send, Math.max(1, (next(now) - now + 500_000) / 1_000_000));
    }

    private synchronized void send() {
        pending = false;
        long now = System.nanoTime(), at = now - now % period;
        ByteBuffer e = ByteBuffer.allocate(EVENT_BYTES).order(ByteOrder.LITTLE_ENDIAN);
        e.putInt(VSYNC).putInt(0).putLong(0 /* display */).putLong(at).putInt(++count).putInt(0);
        timelines(at, (value, wide) -> { if (wide) e.putLong(value); else e.putInt((int) value); });
        e.clear();
        try {
            Os.sendto(sockets[1].getFileDescriptor(), e, 0x40 | 0x4000 /* MSG_DONTWAIT | MSG_NOSIGNAL */, null, 0);
        } catch (Exception full) { return; } // nobody reads any more
        if (rate > 0) schedule();
    }

    private interface Sink { void put(long value, boolean wide); }

    /** VsyncEventData: the interval and the refreshes a frame started now can make. */
    private void timelines(long at, Sink to) {
        to.put(period, true);
        to.put(0, false);          // preferred timeline
        to.put(TIMELINES, false);
        for (int i = 0; i < TIMELINES; i++) {
            long shown = at + (i + 2) * period;
            to.put(at / period + i, true); // vsync id
            to.put(shown - period / 4, true); // deadline
            to.put(shown, true);
        }
        to.put(0, false); // queued buffers
    }

    @Override
    protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
        if (code < 1 || code > 5) return super.onTransact(code, data, reply, flags);
        data.enforceInterface(IFACE);
        if (reply != null) reply.writeNoException();
        switch (code) {
            case 1: // stealReceiveChannel
                reply.writeInt(1);
                reply.writeFileDescriptor(sockets[0].getFileDescriptor());
                reply.writeFileDescriptor(sockets[1].getFileDescriptor());
                break;
            case 2: // setVsyncRate: 0 is "only when asked"
                synchronized (this) { rate = data.readInt(); }
                if (rate > 0) schedule();
                break;
            case 3: schedule(); break; // requestNextVsync
            case 4: { // getLatestVsyncEventData
                reply.writeInt(1);
                long now = System.nanoTime();
                timelines(now - now % period, (value, wide) -> {
                    if (wide) reply.writeLong(value); else reply.writeInt((int) value);
                });
                break;
            }
            default: // getSchedulingPolicy: a parcelable of its size, policy and priority
                reply.writeInt(1);
                reply.writeInt(12);
                reply.writeInt(0);
                reply.writeInt(0);
        }
        return true;
    }
}
