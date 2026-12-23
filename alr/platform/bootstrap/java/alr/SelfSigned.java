package alr;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.KeyPair;
import java.security.Signature;
import java.security.cert.CertificateFactory;
import java.security.cert.X509Certificate;
import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.Locale;
import java.util.TimeZone;
import javax.security.auth.x500.X500Principal;

/** An X.509 certificate that a key pair signs for itself (RFC 5280), as Android's key store keeps with each pair. */
final class SelfSigned {
    private static final byte[] SHA256_RSA = {0x30, 13, 6, 9, 0x2a, (byte) 0x86, 0x48, (byte) 0x86, (byte) 0xf7, 13, 1, 1, 11, 5, 0};
    private static final byte[] SHA256_ECDSA = {0x30, 10, 6, 8, 0x2a, (byte) 0x86, 0x48, (byte) 0xce, 0x3d, 4, 3, 2};

    static X509Certificate certificate(KeyPair pair, X500Principal name, BigInteger serial, Date from, Date to)
            throws GeneralSecurityException {
        boolean rsa = pair.getPrivate().getAlgorithm().equals("RSA");
        byte[] algorithm = rsa ? SHA256_RSA : SHA256_ECDSA, who = name.getEncoded();
        byte[] body = der(0x30, der(0xa0, der(2, new byte[] {2})), // version 3
                der(2, serial.toByteArray()), algorithm, who, der(0x30, time(from), time(to)), who, pair.getPublic().getEncoded());
        Signature s = Signature.getInstance(rsa ? "SHA256withRSA" : "SHA256withECDSA");
        s.initSign(pair.getPrivate());
        s.update(body);
        byte[] whole = der(0x30, body, algorithm, der(3, new byte[1], s.sign()));
        return (X509Certificate) CertificateFactory.getInstance("X.509").generateCertificate(new ByteArrayInputStream(whole));
    }

    /** UTCTime up to 2049, GeneralizedTime from then on. */
    private static byte[] time(Date d) {
        boolean utc = d.getTime() < 2524608000000L;
        SimpleDateFormat f = new SimpleDateFormat(utc ? "yyMMddHHmmss'Z'" : "yyyyMMddHHmmss'Z'", Locale.ROOT);
        f.setTimeZone(TimeZone.getTimeZone("UTC"));
        return der(utc ? 0x17 : 0x18, f.format(d).getBytes(StandardCharsets.US_ASCII));
    }

    private static byte[] der(int tag, byte[]... parts) {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        int length = 0;
        for (byte[] p : parts) length += p.length;
        out.write(tag);
        if (length < 128) out.write(length);
        else {
            byte[] n = BigInteger.valueOf(length).toByteArray();
            int skip = n[0] == 0 ? 1 : 0; // the sign
            out.write(0x80 | n.length - skip);
            out.write(n, skip, n.length - skip);
        }
        for (byte[] p : parts) out.write(p, 0, p.length);
        return out.toByteArray();
    }
}
