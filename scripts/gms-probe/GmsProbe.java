import android.location.Location;

import com.google.android.gms.auth.GoogleAuthUtil;
import com.google.android.gms.auth.api.signin.GoogleSignIn;
import com.google.android.gms.auth.api.signin.GoogleSignInAccount;
import com.google.android.gms.common.CommonStatusCodes;
import com.google.android.gms.common.ConnectionResult;
import com.google.android.gms.common.GoogleApiAvailability;
import com.google.android.gms.common.Status;
import com.google.android.gms.common.api.GoogleApiClient;
import com.google.android.gms.common.api.PendingResult;
import com.google.android.gms.common.api.ResultCallback;
import com.google.android.gms.dynamic.ObjectWrapper;
import com.google.android.gms.location.FusedLocationProviderClient;
import com.google.android.gms.location.LocationAvailability;
import com.google.android.gms.location.LocationCallback;
import com.google.android.gms.location.LocationRequest;
import com.google.android.gms.location.LocationResult;
import com.google.android.gms.location.LocationServices;
import com.google.android.gms.tasks.Task;
import com.google.android.gms.tasks.TaskCompletionSource;
import com.google.android.gms.tasks.Tasks;

import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;

/**
 * Headless smoke probe for ALR's GMS provider.
 *
 * <p>Prints one stable line per area and a final PASS/FAIL. It avoids relying
 * on Android UI or on a location fix existing, so it behaves the same on a
 * device and on a plain JVM with the SDK stubs.
 */
public final class GmsProbe {
    static void emit(String line) {
        System.out.println(line);
        try { android.util.Log.i("ALRProbe", "GmsProbe " + line); } catch (Throwable ignored) {}
    }

    public static void main(String[] args) throws Exception {
        boolean pass = true;

        GoogleApiAvailability availability = GoogleApiAvailability.getInstance();
        int availabilityCode = availability.isGooglePlayServicesAvailable(null);
        boolean resolvable =
                availability.isUserResolvableError(CommonStatusCodes.SERVICE_MISSING);
        String error = availability.getErrorString(CommonStatusCodes.SERVICE_MISSING);
        pass &= availabilityCode == CommonStatusCodes.SUCCESS && resolvable;
        emit("GmsProbe availability=" + availabilityCode
                + " resolvable=" + resolvable + " error=" + error);

        ConnectionResult connection = ConnectionResult.RESULT_SUCCESS;
        pass &= connection.isSuccess() && connection.getErrorCode() == ConnectionResult.SUCCESS;
        emit("GmsProbe connection ok=" + connection.isSuccess()
                + " code=" + connection.getErrorCode());

        Status status = new Status(CommonStatusCodes.SUCCESS, "probe");
        pass &= status.isSuccess();
        emit("GmsProbe status ok=" + status.isSuccess()
                + " code=" + status.getStatusCode());

        CountDownLatch connectedLatch = new CountDownLatch(1);
        AtomicInteger connectedCount = new AtomicInteger();
        GoogleApiClient client = new GoogleApiClient.Builder(null)
                .addApi(LocationServices.API)
                .addConnectionCallbacks(new GoogleApiClient.ConnectionCallbacks() {
                    @Override
                    public void onConnected(android.os.Bundle hint) {
                        connectedCount.incrementAndGet();
                        connectedLatch.countDown();
                    }

                    @Override
                    public void onConnectionSuspended(int cause) {}
                })
                .addOnConnectionFailedListener(result -> {})
                .build();
        // connect() exercises the asynchronous path; blockingConnect() guarantees
        // the callback fires even when the caller is the main looper thread.
        client.connect();
        ConnectionResult blocking = client.blockingConnect(5, TimeUnit.SECONDS);
        boolean connected = connectedLatch.await(5, TimeUnit.SECONDS);
        pass &= connected && blocking.isSuccess() && connectedCount.get() == 1;
        emit("GmsProbe client connected=" + connected
                + " callbacks=" + connectedCount.get());
        client.disconnect();

        PendingResult<Status> pending = new PendingResult<Status>() {
            @Override public Status await() { return status; }
            @Override public Status await(long time, TimeUnit unit) { return status; }
            @Override public void setResultCallback(ResultCallback<? super Status> callback) {
                callback.onResult(status);
            }
            @Override public void cancel() {}
            @Override public boolean isCanceled() { return false; }
            @Override public Status getStatus() { return status; }
        };
        AtomicReference<Status> pendingResult = new AtomicReference<>();
        pending.setResultCallback(pendingResult::set);
        pass &= pendingResult.get() != null && pending.await().getStatusCode() == 0;
        emit("GmsProbe pending delivered=" + (pendingResult.get() != null)
                + " code=" + pending.await().getStatusCode());

        Task<Integer> task = Tasks.forResult(7);
        TaskCompletionSource<String> source = new TaskCompletionSource<>();
        Task<String> sourceTask = source.getTask();
        AtomicReference<String> sourceResult = new AtomicReference<>();
        sourceTask.addOnCompleteListener(Runnable::run,
                completed -> sourceResult.set(completed.getResult()));
        source.setResult("nine");
        boolean duplicateRejected = !source.trySetResult("ten");
        Task<List<Task<?>>> allComplete = Tasks.whenAllComplete(task, sourceTask);
        Task<List<?>> allSuccess = Tasks.whenAllSuccess(task, sourceTask);
        pass &= Tasks.await(task) == 7 && "nine".equals(sourceResult.get())
                && duplicateRejected
                && Tasks.await(allComplete).size() == 2
                && Tasks.await(allSuccess).size() == 2;
        emit("GmsProbe tasks result=" + Tasks.await(task)
                + " listener=" + sourceResult.get()
                + " combined=" + Tasks.await(allComplete).size());

        LocationRequest request = new LocationRequest.Builder(1000L)
                .setFastestInterval(500L)
                .setPriority(LocationRequest.PRIORITY_HIGH_ACCURACY)
                .setSmallestDisplacement(1.5f)
                .build();
        FusedLocationProviderClient fused = LocationServices.getFusedLocationProviderClient(null);
        Task<Location> last = fused.getLastLocation();
        Task<Location> current = fused.getCurrentLocation(request);
        AtomicBoolean callbackSeen = new AtomicBoolean();
        LocationCallback callback = new LocationCallback() {
            @Override
            public void onLocationAvailability(LocationAvailability result) {
                callbackSeen.set(true);
            }
        };
        fused.requestLocationUpdates(request, callback, null);
        fused.removeLocationUpdates(callback);
        boolean locationResultWorks = LocationResult.create((Location) null).getLastLocation() == null
                && LocationAvailability.create(true, 0).isLocationAvailable();
        pass &= request.getInterval() == 1000L && last.isComplete() && current.isComplete()
                && callbackSeen.get() && locationResultWorks;
        emit("GmsProbe location interval=" + request.getInterval()
                + " priority=" + request.getPriority()
                + " lastComplete=" + last.isComplete()
                + " callback=" + callbackSeen.get());

        GoogleSignInAccount account = GoogleSignIn.getLastSignedInAccount(null);
        boolean hasEmail = GoogleSignIn.hasPermissions(account, "email");
        boolean hasUnknown = GoogleSignIn.hasPermissions(account, "not-a-scope");
        pass &= account != null && hasEmail && !hasUnknown;
        emit("GmsProbe signin account=" + (account != null)
                + " email=" + hasEmail + " unknown=" + hasUnknown);

        String accountId = GoogleAuthUtil.getAccountId(null, "probe@example.invalid");
        pass &= accountId != null && accountId.startsWith("alr-");
        emit("GmsProbe auth accountId=" + (accountId != null
                && accountId.startsWith("alr-")));

        Object value = new Object();
        boolean roundTrip = ObjectWrapper.unwrap(ObjectWrapper.wrap(value)) == value;
        pass &= roundTrip;
        emit("GmsProbe dynamic roundtrip=" + roundTrip);

        emit("GmsProbe " + (pass ? "PASS" : "FAIL"));
        if (!pass) System.exit(1);
    }

    private GmsProbe() {}
}
