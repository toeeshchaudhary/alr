package alr;

import android.app.Activity;
import android.app.Application;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.service.wallpaper.WallpaperService;
import android.util.Log;
import android.view.SurfaceHolder;
import android.view.SurfaceView;

import java.lang.reflect.Field;
import java.lang.reflect.Method;

/**
 * The live wallpaper preview, which a phone's system has: an app that asks for it gets its wallpaper in the window.
 * The engine draws into a SurfaceView of a plain activity instead of a window of its own.
 */
final class LiveWallpaper {
    private static final String TAG = "ALRMini";
    /** The activity it is shown in. */
    static final String ACTIVITY = "android.app.Activity";
    private static ServiceInfo wanted;

    /** Whether the intent asks for the preview of a wallpaper of this app. */
    static boolean asked(Intent i) {
        if (i == null || i.getAction() == null) return false;
        ComponentName which = null;
        if (i.getAction().equals("android.service.wallpaper.CHANGE_LIVE_WALLPAPER"))
            which = i.getParcelableExtra("android.service.wallpaper.extra.LIVE_WALLPAPER_COMPONENT");
        else if (!i.getAction().equals("android.service.wallpaper.LIVE_WALLPAPER_CHOOSER")) return false;
        ServiceInfo found = null;
        for (ServiceInfo s : MiniRuntime.hostedServices.values())
            if (which != null ? which.getClassName().equals(s.name) : "android.permission.BIND_WALLPAPER".equals(s.permission)) found = s;
        if (found != null) wanted = found;
        return found != null;
    }

    /** Called with the activity on screen: put the wallpaper into the one started for it. */
    static void fill(Activity a) {
        ServiceInfo info = wanted;
        if (info == null || a.getClass() != Activity.class) return;
        wanted = null;
        SurfaceView view = new SurfaceView(a);
        a.setContentView(view);
        view.getHolder().addCallback(new SurfaceHolder.Callback() {
            private WallpaperService.Engine engine;
            @Override public void surfaceCreated(SurfaceHolder h) {}
            @Override public void surfaceChanged(SurfaceHolder h, int format, int w, int hh) {
                try {
                    boolean first = engine == null;
                    if (first) engine = make(info, a, w, hh);
                    SurfaceHolder own = engine.getSurfaceHolder();
                    set(own, "mSurface", h.getSurface());
                    own.getClass().getMethod("setSurfaceFrameSize", int.class, int.class).invoke(own, w, hh);
                    if (first) {
                        engine.onCreate(own);
                        engine.onSurfaceCreated(own);
                    }
                    engine.onSurfaceChanged(own, format, w, hh);
                    engine.onSurfaceRedrawNeeded(own);
                    if (!first) return;
                    set(engine, "mReportedVisible", true);
                    engine.onVisibilityChanged(true);
                    view.setOnTouchListener((v, e) -> { engine.onTouchEvent(e); return true; });
                    Log.i(TAG, "live wallpaper " + info.name + " " + w + "x" + hh);
                } catch (ReflectiveOperationException e) { throw new RuntimeException("live wallpaper " + info.name, e); }
            }
            @Override public void surfaceDestroyed(SurfaceHolder h) {
                if (engine == null) return;
                engine.onVisibilityChanged(false);
                engine.onSurfaceDestroyed(engine.getSurfaceHolder());
                engine.onDestroy();
                engine = null;
            }
        });
    }

    private static WallpaperService.Engine make(ServiceInfo info, Activity a, int w, int h) throws ReflectiveOperationException {
        Application app = a.getApplication();
        WallpaperService s = (WallpaperService) app.getClassLoader().loadClass(info.name).getDeclaredConstructor().newInstance();
        Class<?> thread = Class.forName("android.app.ActivityThread");
        Method attach = android.app.Service.class.getMethod("attach", Context.class, thread, String.class, android.os.IBinder.class, Application.class, Object.class);
        attach.invoke(s, app.getBaseContext(), thread.getMethod("currentActivityThread").invoke(null), info.name, new android.os.Binder(), app,
                android.app.ActivityManager.class.getMethod("getService").invoke(null));
        s.onCreate();
        WallpaperService.Engine e = s.onCreateEngine();
        // What the engine asks its connection to the system for: here it only says that this is a preview.
        Class<?> wrapper = Class.forName("android.service.wallpaper.WallpaperService$IWallpaperEngineWrapper");
        Class<?> unsafe = Class.forName("sun.misc.Unsafe");
        Field one = unsafe.getDeclaredField("theUnsafe");
        one.setAccessible(true);
        Object connection = unsafe.getMethod("allocateInstance", Class.class).invoke(one.get(null), wrapper);
        set(connection, "mIsPreview", true);
        set(connection, "mReqWidth", w);
        set(connection, "mReqHeight", h);
        set(e, "mIWallpaperEngine", connection);
        set(e, "mDisplayContext", a);
        set(e, "mDrawingAllowed", true);
        set(e, "mFixedSizeAllowed", true);
        return e;
    }

    private static void set(Object of, String name, Object value) throws ReflectiveOperationException {
        for (Class<?> c = of.getClass(); c != null; c = c.getSuperclass()) {
            Field f;
            try { f = c.getDeclaredField(name); } catch (NoSuchFieldException e) { continue; }
            f.setAccessible(true);
            f.set(of, value);
            return;
        }
        Log.w(TAG, "live wallpaper: no field " + name); // another Android version: it may do without
    }
}
