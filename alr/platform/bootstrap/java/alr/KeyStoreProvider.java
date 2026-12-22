package alr;

import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProtection;
import android.util.Log;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.security.InvalidAlgorithmParameterException;
import java.security.Key;
import java.security.KeyStore;
import java.security.KeyStoreException;
import java.security.KeyStoreSpi;
import java.security.Provider;
import java.security.ProviderException;
import java.security.SecureRandom;
import java.security.Security;
import java.security.cert.Certificate;
import java.security.spec.AlgorithmParameterSpec;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Date;
import java.util.Enumeration;
import java.util.List;
import javax.crypto.KeyGeneratorSpi;
import javax.crypto.SecretKey;
import javax.crypto.spec.SecretKeySpec;

/** The "AndroidKeyStore" security provider: secret keys that outlive the process. Apps encrypt their
 *  stored data with such a key, and drop the data when the key is gone.
 *
 *  There is no keystore daemon or secure hardware here. Keys are files in the app's data directory,
 *  readable by this user only, and used by the platform's normal ciphers. Key pairs are not offered:
 *  asking for one fails as an unknown algorithm. */
public final class KeyStoreProvider extends Provider {
    private static final String TAG = "ALRMini", NAME = "AndroidKeyStore";
    private static volatile File dir;

    public KeyStoreProvider() {
        super(NAME, 1.0, "ALR key store");
        put("KeyStore." + NAME, Store.class.getName());
        for (String a : new String[] {"AES", "HmacSHA1", "HmacSHA224", "HmacSHA256", "HmacSHA384", "HmacSHA512"})
            putService(new Service(this, "KeyGenerator", a, Generator.class.getName(), null, null) {
                @Override
                public Object newInstance(Object param) {
                    return new Generator(getAlgorithm());
                }
            });
    }

    static void install(File dataDir) {
        dir = new File(dataDir, "alr_keystore");
        if (Security.getProvider(NAME) == null) Security.addProvider(new KeyStoreProvider());
    }

    /** One file per key: its name is the alias in hex, so any alias is a valid name. */
    private static File file(String alias) {
        StringBuilder s = new StringBuilder();
        for (byte b : alias.getBytes(StandardCharsets.UTF_8)) s.append(String.format("%02x", b));
        // File names end at 255 bytes; a longer alias goes by its hash.
        if (s.length() > 200) {
            try {
                byte[] h = java.security.MessageDigest.getInstance("SHA-256").digest(alias.getBytes(StandardCharsets.UTF_8));
                s.setLength(0);
                s.append("long-");
                for (byte b : h) s.append(String.format("%02x", b));
            } catch (java.security.GeneralSecurityException e) { throw new ProviderException(e); }
        }
        return new File(dir, s.toString());
    }

    private record Entry(String alias, SecretKey key, Date created) {}

    private static Entry read(File f) {
        if (!f.isFile()) return null;
        try (DataInputStream in = new DataInputStream(new ByteArrayInputStream(Files.readAllBytes(f.toPath())))) {
            String alias = in.readUTF(), algorithm = in.readUTF();
            Date created = new Date(in.readLong());
            byte[] key = new byte[in.readInt()];
            in.readFully(key);
            return new Entry(alias, new SecretKeySpec(key, algorithm), created);
        } catch (IOException | RuntimeException e) {
            Log.w(TAG, "key store: unreadable entry: " + e);
            return null;
        }
    }

    private static synchronized void write(String alias, SecretKey key) throws IOException {
        byte[] raw = key.getEncoded();
        if (raw == null) throw new IOException("key has no encoding");
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        DataOutputStream out = new DataOutputStream(bytes);
        out.writeUTF(alias);
        out.writeUTF(key.getAlgorithm());
        out.writeLong(System.currentTimeMillis());
        out.writeInt(raw.length);
        out.write(raw);
        if (!dir.isDirectory() && !dir.mkdirs() && !dir.isDirectory()) throw new IOException("no directory " + dir);
        dir.setReadable(false, false);
        dir.setReadable(true, true);
        dir.setExecutable(false, false);
        dir.setExecutable(true, true);
        File tmp = Files.createTempFile(dir.toPath(), "new", ".tmp").toFile(); // 0600, renamed over: never half a key
        try {
            try (FileOutputStream f = new FileOutputStream(tmp)) {
                f.write(bytes.toByteArray());
                f.getFD().sync();
            }
            Files.move(tmp.toPath(), file(alias).toPath(), StandardCopyOption.ATOMIC_MOVE);
        } finally { tmp.delete(); }
    }

    static final class Generator extends KeyGeneratorSpi {
        private final String algorithm;
        private KeyGenParameterSpec spec;
        private SecureRandom random = new SecureRandom();

        Generator(String algorithm) { this.algorithm = algorithm; }

        @Override
        protected void engineInit(SecureRandom r) { throw needsSpec(); }

        @Override
        protected void engineInit(int size, SecureRandom r) { throw needsSpec(); }

        private static UnsupportedOperationException needsSpec() {
            return new UnsupportedOperationException("Cannot initialize without a KeyGenParameterSpec parameter");
        }

        @Override
        protected void engineInit(AlgorithmParameterSpec p, SecureRandom r) throws InvalidAlgorithmParameterException {
            if (!(p instanceof KeyGenParameterSpec s))
                throw new InvalidAlgorithmParameterException("Cannot initialize without a KeyGenParameterSpec parameter");
            int size = s.getKeySize();
            if (algorithm.equals("AES") ? size != -1 && size != 128 && size != 192 && size != 256
                    : size != -1 && (size < 64 || size % 8 != 0))
                throw new InvalidAlgorithmParameterException("Unsupported key size: " + size);
            spec = s;
            if (r != null) random = r;
        }

        @Override
        protected SecretKey engineGenerateKey() {
            if (spec == null) throw new IllegalStateException("Not initialized");
            int bits = spec.getKeySize();
            if (bits == -1) bits = algorithm.equals("AES") ? 128 : Integer.parseInt(algorithm.substring(7).replaceFirst("^1$", "160"));
            byte[] raw = new byte[bits / 8];
            random.nextBytes(raw);
            SecretKey key = new SecretKeySpec(raw, algorithm);
            try {
                write(spec.getKeystoreAlias(), key);
            } catch (IOException e) { throw new ProviderException("Failed to store the key", e); }
            return key;
        }
    }

    public static final class Store extends KeyStoreSpi {
        private static Entry entry(String alias) { return alias == null ? null : read(file(alias)); }

        @Override
        public Key engineGetKey(String alias, char[] password) {
            Entry e = entry(alias);
            return e == null ? null : e.key;
        }

        @Override
        public KeyStore.Entry engineGetEntry(String alias, KeyStore.ProtectionParameter p) {
            Entry e = entry(alias);
            return e == null ? null : new KeyStore.SecretKeyEntry(e.key);
        }

        @Override
        public void engineSetEntry(String alias, KeyStore.Entry entry, KeyStore.ProtectionParameter p) throws KeyStoreException {
            if (!(entry instanceof KeyStore.SecretKeyEntry s))
                throw new KeyStoreException("Only secret keys are supported");
            if (p != null && !(p instanceof KeyProtection))
                throw new KeyStoreException("Unsupported protection parameter: " + p.getClass().getName());
            store(alias, s.getSecretKey());
        }

        @Override
        public void engineSetKeyEntry(String alias, Key key, char[] password, Certificate[] chain) throws KeyStoreException {
            if (!(key instanceof SecretKey s)) throw new KeyStoreException("Only secret keys are supported");
            store(alias, s);
        }

        private static void store(String alias, SecretKey key) throws KeyStoreException {
            try {
                write(alias, key);
            } catch (IOException e) { throw new KeyStoreException("Failed to store the key", e); }
        }

        @Override
        public void engineDeleteEntry(String alias) throws KeyStoreException {
            File f = file(alias);
            if (!f.delete() && f.exists()) throw new KeyStoreException("Failed to delete entry: " + alias);
        }

        @Override
        public Enumeration<String> engineAliases() {
            List<String> names = new ArrayList<>();
            File[] files = dir.listFiles();
            if (files != null)
                for (File f : files) {
                    Entry e = f.getName().endsWith(".tmp") ? null : read(f);
                    if (e != null) names.add(e.alias);
                }
            return Collections.enumeration(names);
        }

        @Override
        public int engineSize() { return Collections.list(engineAliases()).size(); }

        @Override
        public boolean engineContainsAlias(String alias) { return entry(alias) != null; }

        @Override
        public boolean engineIsKeyEntry(String alias) { return entry(alias) != null; }

        @Override
        public Date engineGetCreationDate(String alias) {
            Entry e = entry(alias);
            return e == null ? null : e.created;
        }

        @Override
        public boolean engineIsCertificateEntry(String alias) { return false; }

        @Override
        public Certificate engineGetCertificate(String alias) { return null; }

        @Override
        public Certificate[] engineGetCertificateChain(String alias) { return null; }

        @Override
        public String engineGetCertificateAlias(Certificate c) { return null; }

        @Override
        public void engineSetKeyEntry(String alias, byte[] key, Certificate[] chain) throws KeyStoreException {
            throw new KeyStoreException("Operation not supported because key encoding is unknown");
        }

        @Override
        public void engineSetCertificateEntry(String alias, Certificate c) throws KeyStoreException {
            throw new KeyStoreException("Certificates are not supported");
        }

        @Override
        public void engineLoad(InputStream in, char[] password) throws IOException {
            if (in != null) throw new IllegalArgumentException("InputStream not supported");
            if (password != null) throw new IllegalArgumentException("password not supported");
        }

        @Override
        public void engineStore(OutputStream out, char[] password) {
            throw new UnsupportedOperationException("Can not serialize AndroidKeyStore to OutputStream");
        }
    }
}
