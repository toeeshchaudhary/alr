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
import java.math.BigInteger;
import java.security.GeneralSecurityException;
import java.security.InvalidAlgorithmParameterException;
import java.security.Key;
import java.security.KeyFactory;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.security.KeyPairGeneratorSpi;
import java.security.KeyStore;
import java.security.KeyStoreException;
import java.security.KeyStoreSpi;
import java.security.PrivateKey;
import java.security.Provider;
import java.security.ProviderException;
import java.security.SecureRandom;
import java.security.Security;
import java.security.cert.Certificate;
import java.security.cert.CertificateFactory;
import java.security.spec.AlgorithmParameterSpec;
import java.security.spec.ECGenParameterSpec;
import java.security.spec.PKCS8EncodedKeySpec;
import java.security.spec.RSAKeyGenParameterSpec;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Date;
import java.util.Enumeration;
import java.util.List;
import javax.crypto.KeyGeneratorSpi;
import javax.crypto.SecretKey;
import javax.crypto.spec.SecretKeySpec;
import javax.security.auth.x500.X500Principal;

/** The "AndroidKeyStore" security provider: keys that outlive the process. Apps encrypt their
 *  stored data with such a key, and drop the data when the key is gone.
 *
 *  There is no keystore daemon or secure hardware here. Keys are files in the app's data directory,
 *  readable by this user only, and used by the platform's normal ciphers. Nothing here
 *  claims otherwise: attestation and StrongBox are refused. */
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
        for (String a : new String[] {"RSA", "EC"})
            putService(new Service(this, "KeyPairGenerator", a, PairGenerator.class.getName(), null, null) {
                @Override
                public Object newInstance(Object param) { return new PairGenerator(getAlgorithm()); }
            });
    }

    static void install(File dataDir) {
        dir = new File(dataDir, "alr_keystore");
        if (Security.getProvider(NAME) != null) return;
        Security.addProvider(new KeyStoreProvider());
        Security.addProvider(new Ciphers());
    }

    /** What apps name to use these keys with. They are ordinary keys, so it is the platform's own ciphers. */
    private static final class Ciphers extends Provider {
        Ciphers() {
            super("AndroidKeyStoreBCWorkaround", 1.0, "ALR key store ciphers");
            Provider platform = Security.getProvider("AndroidOpenSSL");
            if (platform == null) return;
            for (Service s : platform.getServices())
                if (s.getType().equals("Cipher") || s.getType().equals("Mac") || s.getType().equals("Signature"))
                    putService(new Service(this, s.getType(), s.getAlgorithm(), s.getClassName(), null, null) {
                        @Override
                        public Object newInstance(Object param) throws java.security.NoSuchAlgorithmException { return s.newInstance(param); }
                        @Override
                        public boolean supportsParameter(Object key) { return s.supportsParameter(key); }
                    });
        }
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

    /** `certificate`: null for a secret key. */
    private record Entry(String alias, Key key, Certificate certificate, Date created) {}

    private static final String PAIR = "pair:"; // before the algorithm of a private key; its certificate follows

    private static Entry read(File f) {
        if (!f.isFile()) return null;
        try (DataInputStream in = new DataInputStream(new ByteArrayInputStream(Files.readAllBytes(f.toPath())))) {
            String alias = in.readUTF(), algorithm = in.readUTF();
            Date created = new Date(in.readLong());
            byte[] key = new byte[in.readInt()];
            in.readFully(key);
            if (!algorithm.startsWith(PAIR)) return new Entry(alias, new SecretKeySpec(key, algorithm), null, created);
            return new Entry(alias, KeyFactory.getInstance(algorithm.substring(PAIR.length())).generatePrivate(new PKCS8EncodedKeySpec(key)),
                    CertificateFactory.getInstance("X.509").generateCertificate(in), created);
        } catch (IOException | GeneralSecurityException | RuntimeException e) {
            Log.w(TAG, "key store: unreadable entry: " + e);
            return null;
        }
    }

    private static synchronized void write(String alias, Key key, Certificate certificate) throws IOException {
        byte[] raw = key.getEncoded();
        if (raw == null) throw new IOException("key has no encoding");
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        DataOutputStream out = new DataOutputStream(bytes);
        out.writeUTF(alias);
        out.writeUTF((certificate == null ? "" : PAIR) + key.getAlgorithm());
        out.writeLong(System.currentTimeMillis());
        out.writeInt(raw.length);
        out.write(raw);
        try {
            if (certificate != null) out.write(certificate.getEncoded());
        } catch (GeneralSecurityException e) { throw new IOException(e); }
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
                write(spec.getKeystoreAlias(), key, null);
            } catch (IOException e) { throw new ProviderException("Failed to store the key", e); }
            return key;
        }
    }

    static final class PairGenerator extends KeyPairGeneratorSpi {
        private final String algorithm;
        private String alias;
        private AlgorithmParameterSpec shape;
        private X500Principal subject;
        private BigInteger serial;
        private Date from, to;

        PairGenerator(String algorithm) { this.algorithm = algorithm; }

        @Override
        public void initialize(int size, SecureRandom r) {
            throw new IllegalArgumentException("KeyGenParameterSpec required to initialize this KeyPairGenerator");
        }

        @Override
        @SuppressWarnings("deprecation")
        public void initialize(AlgorithmParameterSpec p, SecureRandom r) throws InvalidAlgorithmParameterException {
            int size;
            AlgorithmParameterSpec wanted;
            if (p instanceof KeyGenParameterSpec s) {
                if (s.getAttestationChallenge() != null) throw new ProviderException("No hardware to attest keys with");
                if (s.isStrongBoxBacked()) throw new android.security.keystore.StrongBoxUnavailableException("No StrongBox");
                alias = s.getKeystoreAlias();
                size = s.getKeySize();
                wanted = s.getAlgorithmParameterSpec();
                subject = s.getCertificateSubject();
                serial = s.getCertificateSerialNumber();
                from = s.getCertificateNotBefore();
                to = s.getCertificateNotAfter();
            } else if (p instanceof android.security.KeyPairGeneratorSpec s) { // before Android 6
                alias = s.getKeystoreAlias();
                size = s.getKeySize();
                wanted = s.getAlgorithmParameterSpec();
                subject = s.getSubjectDN();
                serial = s.getSerialNumber();
                from = s.getStartDate();
                to = s.getEndDate();
            } else throw new InvalidAlgorithmParameterException("KeyGenParameterSpec required to initialize this KeyPairGenerator");
            if (algorithm.equals("RSA")) {
                if (wanted == null) wanted = new RSAKeyGenParameterSpec(size <= 0 ? 2048 : size, RSAKeyGenParameterSpec.F4);
                if (!(wanted instanceof RSAKeyGenParameterSpec)) throw new InvalidAlgorithmParameterException("RSA only accepts RSAKeyGenParameterSpec");
            } else {
                if (wanted == null) wanted = new ECGenParameterSpec(switch (size) {
                    case -1, 0, 256 -> "secp256r1";
                    case 224 -> "secp224r1";
                    case 384 -> "secp384r1";
                    case 521 -> "secp521r1";
                    default -> throw new InvalidAlgorithmParameterException("Unsupported EC key size: " + size);
                });
                if (!(wanted instanceof ECGenParameterSpec)) throw new InvalidAlgorithmParameterException("EC only accepts ECGenParameterSpec");
            }
            shape = wanted;
        }

        @Override
        public KeyPair generateKeyPair() {
            if (shape == null) throw new IllegalStateException("Not initialized");
            try {
                KeyPairGenerator g = KeyPairGenerator.getInstance(algorithm); // the platform's
                g.initialize(shape);
                KeyPair pair = g.generateKeyPair();
                write(alias, pair.getPrivate(), SelfSigned.certificate(pair, subject, serial, from, to));
                return pair;
            } catch (GeneralSecurityException | IOException e) { throw new ProviderException("Failed to generate key pair", e); }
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
            if (e == null) return null;
            if (e.key instanceof SecretKey s) return new KeyStore.SecretKeyEntry(s);
            return new KeyStore.PrivateKeyEntry((PrivateKey) e.key, new Certificate[] {e.certificate});
        }

        @Override
        public void engineSetEntry(String alias, KeyStore.Entry entry, KeyStore.ProtectionParameter p) throws KeyStoreException {
            if (p != null && !(p instanceof KeyProtection))
                throw new KeyStoreException("Unsupported protection parameter: " + p.getClass().getName());
            if (entry instanceof KeyStore.SecretKeyEntry s) store(alias, s.getSecretKey(), null);
            else if (entry instanceof KeyStore.PrivateKeyEntry k) store(alias, k.getPrivateKey(), k.getCertificate());
            else throw new KeyStoreException("Only secret keys and private keys are supported");
        }

        @Override
        public void engineSetKeyEntry(String alias, Key key, char[] password, Certificate[] chain) throws KeyStoreException {
            boolean pair = key instanceof PrivateKey && chain != null && chain.length > 0;
            if (!pair && !(key instanceof SecretKey)) throw new KeyStoreException("Neither a secret key nor a private key with its certificate");
            store(alias, key, pair ? chain[0] : null);
        }

        private static void store(String alias, Key key, Certificate certificate) throws KeyStoreException {
            try {
                write(alias, key, certificate);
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
        public Certificate engineGetCertificate(String alias) {
            Entry e = entry(alias);
            return e == null ? null : e.certificate;
        }

        @Override
        public Certificate[] engineGetCertificateChain(String alias) {
            Certificate c = engineGetCertificate(alias);
            return c == null ? null : new Certificate[] {c};
        }

        @Override
        public String engineGetCertificateAlias(Certificate c) {
            for (String alias : Collections.list(engineAliases()))
                if (c != null && c.equals(engineGetCertificate(alias))) return alias;
            return null;
        }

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
