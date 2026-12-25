package alr;

import android.accounts.Account;
import android.accounts.AccountManager;
import android.content.ComponentName;
import android.content.Intent;
import android.os.Binder;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Parcel;
import android.os.RemoteException;
import android.util.Log;
import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * AccountManager. Google's accounts live in microG's own data, which ALR attaches only to microG's sign-in screen and
 * to Google's Play Store (ALR_ACCOUNTS says where). Every other app is told that there are none, and has only the
 * accounts of the kinds it brings an authenticator for, in its own data.
 * Tokens come from the authenticators; nothing here talks to Google or logs a secret.
 */
final class Accounts implements SystemStubs.Handler {
    private static final String TAG = "ALRAccounts", GOOGLE = "com.google";
    private static final String DIR = System.getenv("ALR_ACCOUNTS");
    private static final int VISIBLE = 1;

    private JSONArray accounts;

    /** An authenticator service, bound when first needed. */
    private static final class Service {
        final ComponentName name;
        final boolean own;
        IBinder binder;
        boolean binding;
        Service(ComponentName name, boolean own) { this.name = name; this.own = own; }
    }
    private final Service google = new Service(new ComponentName(MiniRuntime.GMS_PACKAGE, "org.microg.gms.auth.loginservice.GoogleLoginService"), false);
    private Map<String, Service> own;

    /** The kinds of account the app has authenticators for. */
    private synchronized Map<String, Service> own() {
        if (own != null) return own;
        Map<String, Service> found = new HashMap<>();
        if (DIR == null) for (android.content.pm.ServiceInfo s : MiniRuntime.hostedServices.values()) {
            int xml = s.metaData == null ? 0 : s.metaData.getInt(AccountManager.AUTHENTICATOR_META_DATA_NAME);
            if (xml == 0) continue;
            android.content.res.Resources res = app().getResources();
            try (android.content.res.XmlResourceParser x = res.getXml(xml)) {
                while (x.next() != org.xmlpull.v1.XmlPullParser.START_TAG) if (x.getEventType() == org.xmlpull.v1.XmlPullParser.END_DOCUMENT) break;
                android.content.res.TypedArray a = res.obtainAttributes(x, new int[] {android.R.attr.accountType});
                String type = a.getString(0);
                a.recycle();
                if (type != null && !type.equals(GOOGLE)) found.put(type, new Service(new ComponentName(s.packageName, s.name), true));
            } catch (Exception e) { Log.w(TAG, "authenticator " + s.name + ": " + e); }
        }
        return own = found;
    }

    private Service service(String type) { return DIR != null ? google : own().get(type); }

    /** Does this app get to the user's accounts? */
    static boolean here() { return DIR != null; }

    /** The answer to "which account?" when there is one only; null for any other intent. */
    static Intent choice(Intent i) {
        if (i == null || i.getComponent() == null || !i.getComponent().getClassName().equals("android.accounts.ChooseTypeAndAccountActivity")) return null;
        Account[] all = SELF.list(null);
        return all.length != 1 ? null : new Intent().putExtra(AccountManager.KEY_ACCOUNT_NAME, all[0].name)
                .putExtra(AccountManager.KEY_ACCOUNT_TYPE, all[0].type);
    }

    static final Accounts SELF = new Accounts();

    // ------------------------------------------------------------------ the store

    private static File dir() { return DIR != null ? new File(DIR) : app().getFilesDir().getParentFile(); }
    private static android.content.Context app() {
        try {
            android.content.Context c = Packages.context();
            if (c != null) return c;
        } catch (Exception ignored) {}
        throw new IllegalStateException("the app is not there yet");
    }
    private static File file() { return new File(dir(), "alr-accounts.json"); }

    private synchronized JSONArray accounts() {
        if (accounts == null) accounts = DIR == null && own().isEmpty() ? new JSONArray() : load();
        return accounts;
    }

    private static JSONArray load() {
        if (file().isFile()) try {
            return new JSONArray(new String(Files.readAllBytes(file().toPath()), StandardCharsets.UTF_8));
        } catch (Exception e) { Log.e(TAG, "cannot read the accounts: " + e.getClass().getName()); }
        return new JSONArray();
    }

    private void save() throws Exception {
        File draft = new File(dir(), "alr-accounts.new");
        Files.deleteIfExists(draft.toPath());
        Files.createFile(draft.toPath(), java.nio.file.attribute.PosixFilePermissions.asFileAttribute(
                java.nio.file.attribute.PosixFilePermissions.fromString("rw-------")));
        Files.write(draft.toPath(), accounts().toString().getBytes(StandardCharsets.UTF_8));
        Files.move(draft.toPath(), file().toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
    }

    private JSONObject find(Account a) {
        for (int i = 0; a != null && i < accounts().length(); i++) {
            JSONObject o = accounts().optJSONObject(i);
            if (o.optString("name").equals(a.name) && o.optString("type").equals(a.type)) return o;
        }
        return null;
    }

    private Account[] list(String type) {
        List<Account> all = new ArrayList<>();
        for (int i = 0; i < accounts().length(); i++) {
            JSONObject o = accounts().optJSONObject(i);
            if (type == null || type.equals(o.optString("type"))) all.add(new Account(o.optString("name"), o.optString("type")));
        }
        return all.toArray(new Account[0]);
    }

    private static JSONObject part(JSONObject account, String name) throws Exception {
        if (!account.has(name)) account.put(name, new JSONObject());
        return account.getJSONObject(name);
    }

    private boolean add(Account a, String password, Bundle data) throws Exception {
        if (a == null || service(a.type) == null || find(a) != null) return false;
        JSONObject o = new JSONObject().put("name", a.name).put("type", a.type).put("password", password);
        if (data != null) for (String k : data.keySet()) part(o, "data").put(k, data.getString(k));
        accounts().put(o);
        save();
        Log.i(TAG, "account added");
        changed();
        return true;
    }

    private boolean remove(Account a) throws Exception {
        for (int i = 0; a != null && i < accounts().length(); i++) if (accounts().optJSONObject(i) == find(a)) {
            accounts().remove(i);
            save();
            changed();
            return true;
        }
        return false;
    }

    private static void changed() {
        for (String action : new String[] {AccountManager.LOGIN_ACCOUNTS_CHANGED_ACTION, "android.accounts.action.VISIBLE_ACCOUNTS_CHANGED"})
            try { Packages.context().sendBroadcast(new Intent(action)); } catch (Exception e) { Log.w(TAG, "no broadcast: " + e); }
    }

    // ------------------------------------------------------------------ the authenticators

    private interface Ask { void with(Object authenticator, Object response) throws Exception; }

    /** Have the authenticator do something and tell `response`, an IAccountManagerResponse. */
    private void ask(String type, IBinder response, Ask ask) {
        IBinder relay = SystemStubs.service("account response", "android.accounts.IAccountAuthenticatorResponse", (m, data, reply) -> {
            if (m.equals("onResult")) answer(response, data.readTypedObject(Bundle.CREATOR));
            else if (m.equals("onError")) fail(response, data.readInt(), data.readString());
            reply.writeNoException();
            return true;
        });
        new Thread(() -> {
            try {
                Service s = service(type);
                IBinder a = s == null ? null : connect(s);
                if (a == null) { fail(response, AccountManager.ERROR_CODE_UNSUPPORTED_OPERATION, "nothing here for this kind of account"); return; }
                // It answers only the system, which is who asks on a phone.
                long self = Binder.clearCallingIdentity();
                if (s.own) Binder.restoreCallingIdentity((long) android.os.Process.SYSTEM_UID << 32 | self & 0xffffffffL);
                try {
                    ask.with(as("android.accounts.IAccountAuthenticator", a), as("android.accounts.IAccountAuthenticatorResponse", relay));
                } finally { Binder.restoreCallingIdentity(self); }
            } catch (Exception e) {
                Log.w(TAG, "authenticator: " + (e.getCause() != null ? e.getCause() : e));
                fail(response, AccountManager.ERROR_CODE_REMOTE_EXCEPTION, String.valueOf(e.getMessage()));
            }
        }, "alr-account").start();
    }

    private static Object as(String iface, IBinder b) throws ReflectiveOperationException {
        return Class.forName(iface + "$Stub").getMethod("asInterface", IBinder.class).invoke(null, b);
    }

    private static IBinder connect(Service s) throws InterruptedException {
        synchronized (s) {
            if (s.binder != null && s.binder.isBinderAlive()) return s.binder;
            s.binder = null;
            if (!s.binding) {
                Intent i = new Intent(AccountManager.ACTION_AUTHENTICATOR_INTENT).setComponent(s.name);
                IBinder connection = SystemStubs.service("account connection", "android.app.IServiceConnection", (m, data, reply) -> {
                    if (!m.equals("connected")) return false;
                    data.readTypedObject(ComponentName.CREATOR);
                    synchronized (s) { s.binder = data.readStrongBinder(); s.notifyAll(); }
                    return true;
                });
                s.binding = s.own ? ServiceBinding.bindOwn(i, connection) : ServiceBinding.bindGoogle(i, connection);
                if (!s.binding) return null;
            }
            for (long end = System.currentTimeMillis() + 30_000; s.binder == null && System.currentTimeMillis() < end;)
                s.wait(1000);
            return s.binder;
        }
    }

    private static void send(IBinder response, String method, Class<?>[] types, Object... args) {
        if (response == null) return;
        try {
            Object r = as("android.accounts.IAccountManagerResponse", response);
            Class.forName("android.accounts.IAccountManagerResponse").getMethod(method, types).invoke(r, args);
        } catch (ReflectiveOperationException e) { Log.w(TAG, "nobody waits for the answer: " + e.getCause()); }
    }

    private static void answer(IBinder response, Bundle result) {
        if (result == null) result = new Bundle();
        result.setClassLoader(Accounts.class.getClassLoader());
        int code = result.getInt(AccountManager.KEY_ERROR_CODE, 0);
        if (code != 0 && !result.containsKey(AccountManager.KEY_INTENT)) fail(response, code, result.getString(AccountManager.KEY_ERROR_MESSAGE));
        else send(response, "onResult", new Class<?>[] {Bundle.class}, result);
    }

    private static void fail(IBinder response, int code, String message) {
        Log.w(TAG, "error " + code + ": " + message);
        send(response, "onError", new Class<?>[] {int.class, String.class}, code, message);
    }

    private static Bundle yes(boolean value) {
        Bundle b = new Bundle();
        b.putBoolean(AccountManager.KEY_BOOLEAN_RESULT, value);
        return b;
    }

    private static final Class<?> RESPONSE = type("android.accounts.IAccountAuthenticatorResponse");
    private static Class<?> type(String name) {
        try { return Class.forName(name); } catch (ClassNotFoundException e) { throw new IllegalStateException(e); }
    }

    private static Bundle caller(Bundle options, int uid, int pid) {
        Bundle o = options == null ? new Bundle() : new Bundle(options);
        o.putInt(AccountManager.KEY_CALLER_UID, uid);
        o.putInt(AccountManager.KEY_CALLER_PID, pid);
        if (o.getString(AccountManager.KEY_ANDROID_PACKAGE_NAME) == null)
            o.putString(AccountManager.KEY_ANDROID_PACKAGE_NAME, ServiceBinding.callerPackage());
        return o;
    }

    // ------------------------------------------------------------------ IAccountManager

    @Override
    public synchronized boolean handle(String m, Parcel in, Parcel out) throws Exception {
        final int uid = Binder.getCallingUid(), pid = Binder.getCallingPid();
        switch (m) {
            case "getAccountsAsUser": case "getAccountsByTypeForPackage": case "getAccountsForPackage": {
                String type = m.equals("getAccountsForPackage") ? null : in.readString();
                Account[] a = list(type);
                out.writeNoException();
                out.writeTypedArray(a, 1);
                return true;
            }
            case "getAccountsAndVisibilityForPackage": {
                in.readString();
                Account[] a = list(in.readString());
                Map<Account, Integer> all = new HashMap<>();
                for (Account x : a) all.put(x, VISIBLE);
                out.writeNoException();
                out.writeMap(all);
                return true;
            }
            case "getAuthenticatorTypes": {
                List<android.accounts.AuthenticatorDescription> types = new ArrayList<>();
                if (DIR != null) types.add(new android.accounts.AuthenticatorDescription(GOOGLE, MiniRuntime.GMS_PACKAGE, 0, 0, 0, 0, true));
                else for (Map.Entry<String, Service> o : own().entrySet())
                    types.add(new android.accounts.AuthenticatorDescription(o.getKey(), o.getValue().name.getPackageName(), 0, 0, 0, 0, false));
                out.writeNoException();
                out.writeTypedArray(types.toArray(new android.accounts.AuthenticatorDescription[0]), 1);
                return true;
            }
            case "getPassword": case "getUserData": case "peekAuthToken": {
                JSONObject o = find(in.readTypedObject(Account.CREATOR));
                String key = m.equals("getPassword") ? null : in.readString();
                JSONObject from = o == null || key == null ? o : o.optJSONObject(m.equals("getUserData") ? "data" : "tokens");
                if (key == null) key = "password";
                out.writeNoException();
                out.writeString(from == null || from.isNull(key) ? null : from.getString(key));
                return true;
            }
            case "setPassword": case "clearPassword": {
                JSONObject o = find(in.readTypedObject(Account.CREATOR));
                if (o != null) { o.put("password", m.equals("setPassword") ? in.readString() : null); save(); }
                out.writeNoException();
                return true;
            }
            case "setUserData": case "setAuthToken": {
                JSONObject o = find(in.readTypedObject(Account.CREATOR));
                String key = in.readString();
                if (o != null && key != null) { part(o, m.equals("setUserData") ? "data" : "tokens").put(key, in.readString()); save(); }
                out.writeNoException();
                return true;
            }
            case "invalidateAuthToken": {
                String type = in.readString(), token = in.readString();
                for (int i = 0; i < accounts().length(); i++) {
                    JSONObject o = accounts().getJSONObject(i), tokens = o.optJSONObject("tokens");
                    if (tokens == null || !o.optString("type").equals(type)) continue;
                    for (Iterator<String> k = tokens.keys(); k.hasNext();) if (tokens.optString(k.next()).equals(token)) k.remove();
                }
                if (accounts().length() > 0) save();
                out.writeNoException();
                return true;
            }
            case "addAccountExplicitly": case "addAccountExplicitlyWithVisibility": {
                boolean ok = add(in.readTypedObject(Account.CREATOR), in.readString(), in.readTypedObject(Bundle.CREATOR));
                out.writeNoException();
                out.writeBoolean(ok);
                return true;
            }
            case "removeAccountExplicitly": {
                boolean ok = remove(in.readTypedObject(Account.CREATOR));
                out.writeNoException();
                out.writeBoolean(ok);
                return true;
            }
            case "removeAccountAsUser": {
                IBinder response = in.readStrongBinder();
                boolean ok = remove(in.readTypedObject(Account.CREATOR));
                out.writeNoException();
                answer(response, yes(ok));
                return true;
            }
            case "setAccountVisibility": case "hasAccountAccess": case "someUserHasAccount": case "accountAuthenticated": {
                boolean known = find(in.readTypedObject(Account.CREATOR)) != null;
                out.writeNoException();
                out.writeBoolean(known);
                return true;
            }
            case "getAccountVisibility": {
                boolean known = find(in.readTypedObject(Account.CREATOR)) != null;
                out.writeNoException();
                out.writeInt(known ? VISIBLE : 3 /* NOT_VISIBLE */);
                return true;
            }
            case "getAccountsByFeatures": case "getAccountByTypeAndFeatures": {
                IBinder response = in.readStrongBinder();
                Account[] a = list(in.readString());
                Bundle b = new Bundle();
                if (m.equals("getAccountsByFeatures")) b.putParcelableArray(AccountManager.KEY_ACCOUNTS, a);
                else if (a.length > 0) {
                    b.putString(AccountManager.KEY_ACCOUNT_NAME, a[0].name);
                    b.putString(AccountManager.KEY_ACCOUNT_TYPE, a[0].type);
                }
                out.writeNoException();
                answer(response, b);
                return true;
            }
            case "hasFeatures": {
                IBinder response = in.readStrongBinder();
                Account a = in.readTypedObject(Account.CREATOR);
                String[] features = in.createStringArray();
                out.writeNoException();
                ask(a == null ? null : a.type, response, (auth, r) -> auth.getClass().getMethod("hasFeatures", RESPONSE, Account.class, String[].class).invoke(auth, r, a, features));
                return true;
            }
            case "getAuthToken": {
                IBinder response = in.readStrongBinder();
                Account a = in.readTypedObject(Account.CREATOR);
                String type = in.readString();
                in.readBoolean(); // notifyOnAuthFailure
                in.readBoolean(); // expectActivityLaunch
                Bundle options = caller(in.readTypedObject(Bundle.CREATOR), uid, pid);
                JSONObject known = find(a), tokens = known == null || DIR != null ? null : known.optJSONObject("tokens");
                out.writeNoException();
                if (known == null) fail(response, AccountManager.ERROR_CODE_BAD_ARGUMENTS, "no such account");
                else if (tokens != null && !tokens.optString(type).isEmpty()) {
                    Bundle b = new Bundle();
                    b.putString(AccountManager.KEY_ACCOUNT_NAME, a.name);
                    b.putString(AccountManager.KEY_ACCOUNT_TYPE, a.type);
                    b.putString(AccountManager.KEY_AUTHTOKEN, tokens.optString(type));
                    answer(response, b);
                } else ask(a.type, response, (auth, r) -> auth.getClass().getMethod("getAuthToken", RESPONSE, Account.class, String.class, Bundle.class)
                        .invoke(auth, r, a, type, options));
                return true;
            }
            case "confirmCredentialsAsUser": {
                IBinder response = in.readStrongBinder();
                out.writeNoException();
                answer(response, yes(true));
                return true;
            }
            case "addAccount": case "addAccountAsUser": case "startAddAccountSession": {
                // Signing in has a window of its own.
                IBinder response = in.readStrongBinder();
                String type = in.readString();
                if (own().containsKey(type) && !m.equals("startAddAccountSession")) { // the app shows its own screen for it
                    String token = in.readString();
                    String[] features = in.createStringArray();
                    in.readBoolean(); // expectActivityLaunch
                    Bundle options = caller(in.readTypedObject(Bundle.CREATOR), uid, pid);
                    out.writeNoException();
                    ask(type, response, (auth, r) -> auth.getClass().getMethod("addAccount", RESPONSE, String.class, String.class, String[].class, Bundle.class)
                            .invoke(auth, r, type, token, features, options));
                    return true;
                }
                out.writeNoException();
                fail(response, here() ? AccountManager.ERROR_CODE_CANCELED : AccountManager.ERROR_CODE_UNSUPPORTED_OPERATION, "no accounts to add here");
                if (here()) Packages.signIn();
                return true;
            }
            default: return false;
        }
    }
}
