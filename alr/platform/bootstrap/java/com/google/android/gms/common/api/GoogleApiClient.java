package com.google.android.gms.common.api;

import android.app.Activity;
import android.content.Context;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.View;

import com.google.android.gms.common.ConnectionResult;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.TimeUnit;

/**
 * Entry point for using Google APIs.
 *
 * <p>ALR runs the provider in the same process as the application, so a
 * connection is bookkeeping rather than IPC. {@link #connect()} still delivers
 * callbacks asynchronously (main looper when one exists, otherwise a daemon
 * thread) and {@link #blockingConnect()} connects synchronously, matching the
 * documented GMS contract closely enough for ordinary callers.
 */
public class GoogleApiClient {
    /** Nested names are the ones most application source compiles against. */
    public interface ConnectionCallbacks extends com.google.android.gms.common.api.ConnectionCallbacks {}

    public interface OnConnectionFailedListener
            extends com.google.android.gms.common.api.OnConnectionFailedListener {}

    private final Object lock = new Object();
    private final Context context;
    private final Handler handler;
    private final List<Api<?>> apis;
    private final List<ConnectionCallbacks> connectionCallbacks = new CopyOnWriteArrayList<>();
    private final List<OnConnectionFailedListener> failedListeners = new CopyOnWriteArrayList<>();
    private boolean connected;
    private boolean connecting;
    // Bumped by disconnect so a queued connect cannot resurrect a closed client.
    private int generation;

    private GoogleApiClient(Builder builder) {
        this.context = builder.context;
        this.handler = builder.handler;
        this.apis = new ArrayList<>(builder.apis);
        this.connectionCallbacks.addAll(builder.connectionCallbacks);
        this.failedListeners.addAll(builder.failedListeners);
    }

    public Context getContext() {
        return context;
    }

    public void connect() {
        final int requestedGeneration;
        synchronized (lock) {
            if (connected || connecting) return;
            connecting = true;
            requestedGeneration = ++generation;
        }
        post(() -> completeConnection(requestedGeneration));
    }

    private void completeConnection(int requestedGeneration) {
        boolean fire;
        synchronized (lock) {
            if (requestedGeneration != generation) return;
            fire = !connected;
            connected = true;
            connecting = false;
            lock.notifyAll();
        }
        if (fire) {
            for (ConnectionCallbacks callback : connectionCallbacks) {
                callback.onConnected(null);
            }
        }
    }

    public void disconnect() {
        synchronized (lock) {
            generation++;
            connected = false;
            connecting = false;
        }
    }

    public void reconnect() {
        disconnect();
        connect();
    }

    public boolean isConnected() {
        synchronized (lock) {
            return connected;
        }
    }

    public boolean isConnecting() {
        synchronized (lock) {
            return connecting;
        }
    }

    public ConnectionResult blockingConnect() {
        return blockingConnect(30, TimeUnit.SECONDS);
    }

    /**
     * Connects on the calling thread and fires callbacks inline. The timeout is
     * honoured only for an already expired request; a local connection cannot
     * block on a remote service.
     */
    public ConnectionResult blockingConnect(long timeout, TimeUnit unit) {
        if (timeout <= 0) return new ConnectionResult(ConnectionResult.TIMEOUT);
        boolean fire;
        synchronized (lock) {
            fire = !connected;
            connected = true;
            connecting = false;
            lock.notifyAll();
        }
        if (fire) {
            for (ConnectionCallbacks callback : connectionCallbacks) {
                callback.onConnected(null);
            }
        }
        return ConnectionResult.RESULT_SUCCESS;
    }

    public void addConnectionCallbacks(ConnectionCallbacks callback) {
        if (callback == null) return;
        connectionCallbacks.add(callback);
        if (isConnected()) post(() -> callback.onConnected(null));
    }

    public void addConnectionCallbacks(
            com.google.android.gms.common.api.ConnectionCallbacks callback) {
        if (callback instanceof ConnectionCallbacks) {
            addConnectionCallbacks((ConnectionCallbacks) callback);
        } else if (callback != null) {
            connectionCallbacks.add(new ConnectionCallbacksAdapter(callback));
            if (isConnected()) post(() -> callback.onConnected(null));
        }
    }

    public void registerConnectionCallbacks(ConnectionCallbacks callback) {
        addConnectionCallbacks(callback);
    }

    public void unregisterConnectionCallbacks(ConnectionCallbacks callback) {
        connectionCallbacks.remove(callback);
    }

    public void addOnConnectionFailedListener(OnConnectionFailedListener listener) {
        if (listener != null) failedListeners.add(listener);
    }

    public void addOnConnectionFailedListener(
            com.google.android.gms.common.api.OnConnectionFailedListener listener) {
        if (listener instanceof OnConnectionFailedListener) {
            addOnConnectionFailedListener((OnConnectionFailedListener) listener);
        } else if (listener != null) {
            failedListeners.add(new OnConnectionFailedListenerAdapter(listener));
        }
    }

    public void registerConnectionFailedListener(OnConnectionFailedListener listener) {
        addOnConnectionFailedListener(listener);
    }

    public void unregisterConnectionFailedListener(OnConnectionFailedListener listener) {
        failedListeners.remove(listener);
    }

    public boolean isConnectionFailedListenerRegistered(
            OnConnectionFailedListener listener) {
        return failedListeners.contains(listener);
    }

    public ConnectionResult getConnectionResult(Api<?> api) {
        return ConnectionResult.RESULT_SUCCESS;
    }

    public boolean hasConnectedApi(Api<?> api) {
        return isConnected();
    }

    public <R extends Result> R execute(PendingResult<R> pendingResult) {
        return pendingResult.await();
    }

    public <R extends Result> void execute(PendingResult<R> pendingResult,
            ResultCallback<? super R> callback) {
        pendingResult.setResultCallback(callback);
    }

    private void post(Runnable runnable) {
        if (handler != null && handler.post(runnable)) return;
        try {
            Handler main = new Handler(Looper.getMainLooper());
            if (main.post(runnable)) return;
        } catch (Throwable ignored) {
            // No Android looper (a plain JVM unit test): run on a helper thread.
        }
        Thread thread = new Thread(runnable, "alr-gms-callback");
        thread.setDaemon(true);
        thread.start();
    }

    private static final class ConnectionCallbacksAdapter implements ConnectionCallbacks {
        private final com.google.android.gms.common.api.ConnectionCallbacks delegate;

        ConnectionCallbacksAdapter(com.google.android.gms.common.api.ConnectionCallbacks delegate) {
            this.delegate = delegate;
        }

        @Override
        public void onConnected(Bundle connectionHint) {
            delegate.onConnected(connectionHint);
        }

        @Override
        public void onConnectionSuspended(int cause) {
            delegate.onConnectionSuspended(cause);
        }
    }

    private static final class OnConnectionFailedListenerAdapter
            implements OnConnectionFailedListener {
        private final com.google.android.gms.common.api.OnConnectionFailedListener delegate;

        OnConnectionFailedListenerAdapter(
                com.google.android.gms.common.api.OnConnectionFailedListener delegate) {
            this.delegate = delegate;
        }

        @Override
        public void onConnectionFailed(ConnectionResult result) {
            delegate.onConnectionFailed(result);
        }
    }

    /** Builder for {@link GoogleApiClient}. */
    public static final class Builder {
        private final Context context;
        private final List<Api<?>> apis = new ArrayList<>();
        private final List<ConnectionCallbacks> connectionCallbacks = new ArrayList<>();
        private final List<OnConnectionFailedListener> failedListeners = new ArrayList<>();
        private final List<Scope> scopes = new ArrayList<>();
        private Handler handler;
        private String accountName;
        private View viewForPopups;
        private int gravityForPopups;

        public Builder(Context context) {
            this.context = context;
        }

        public Builder(Context context, ConnectionCallbacks connectedListener,
                OnConnectionFailedListener connectionFailedListener) {
            this(context);
            if (connectedListener != null) addConnectionCallbacks(connectedListener);
            if (connectionFailedListener != null) {
                addOnConnectionFailedListener(connectionFailedListener);
            }
        }

        public <O extends Api.ApiOptions> Builder addApi(Api<O> api) {
            if (api != null) apis.add(api);
            return this;
        }

        public <O extends Api.ApiOptions> Builder addApi(Api<O> api, O options) {
            if (api != null) apis.add(api);
            return this;
        }

        public <O extends Api.ApiOptions> Builder addApiIfAvailable(Api<O> api) {
            return addApi(api);
        }

        public <O extends Api.ApiOptions> Builder addApiIfAvailable(Api<O> api, O options) {
            return addApi(api, options);
        }

        public Builder addConnectionCallbacks(ConnectionCallbacks listener) {
            if (listener != null) connectionCallbacks.add(listener);
            return this;
        }

        public Builder addConnectionCallbacks(
                com.google.android.gms.common.api.ConnectionCallbacks listener) {
            if (listener instanceof ConnectionCallbacks) {
                return addConnectionCallbacks((ConnectionCallbacks) listener);
            }
            if (listener != null) {
                connectionCallbacks.add(new ConnectionCallbacksAdapter(listener));
            }
            return this;
        }

        public Builder addOnConnectionFailedListener(OnConnectionFailedListener listener) {
            if (listener != null) failedListeners.add(listener);
            return this;
        }

        public Builder addOnConnectionFailedListener(
                com.google.android.gms.common.api.OnConnectionFailedListener listener) {
            if (listener instanceof OnConnectionFailedListener) {
                return addOnConnectionFailedListener((OnConnectionFailedListener) listener);
            }
            if (listener != null) {
                failedListeners.add(new OnConnectionFailedListenerAdapter(listener));
            }
            return this;
        }

        public Builder addScope(Scope scope) {
            if (scope != null) scopes.add(scope);
            return this;
        }

        public Builder setAccountName(String accountName) {
            this.accountName = accountName;
            return this;
        }

        public Builder useDefaultAccount() {
            this.accountName = "alr@localhost";
            return this;
        }

        public Builder setHandler(Handler handler) {
            this.handler = handler;
            return this;
        }

        public Builder setViewForPopups(View viewForPopups) {
            this.viewForPopups = viewForPopups;
            return this;
        }

        public Builder setGravityForPopups(int gravityForPopups) {
            this.gravityForPopups = gravityForPopups;
            return this;
        }

        /**
         * Accepted for source compatibility. ALR has no activity lifecycle
         * bridge here, so the client is not connected automatically; callers
         * still call {@link GoogleApiClient#connect()}.
         */
        public Builder enableAutoManage(Activity activity, OnConnectionFailedListener listener) {
            if (listener != null) addOnConnectionFailedListener(listener);
            return this;
        }

        public Builder enableAutoManage(Activity activity, int clientId,
                OnConnectionFailedListener listener) {
            return enableAutoManage(activity, listener);
        }

        public GoogleApiClient build() {
            return new GoogleApiClient(this);
        }
    }
}
