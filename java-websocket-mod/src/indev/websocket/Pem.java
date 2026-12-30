package indev.websocket;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.security.AlgorithmParameters;
import java.security.GeneralSecurityException;
import java.security.InvalidKeyException;
import java.security.KeyFactory;
import java.security.KeyStore;
import java.security.PrivateKey;
import java.security.PublicKey;
import java.security.cert.CertificateException;
import java.security.cert.CertificateFactory;
import java.security.cert.X509Certificate;
import java.security.interfaces.ECPublicKey;
import java.security.spec.PKCS8EncodedKeySpec;
import java.util.Arrays;
import java.util.Base64;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

final class Pem {
    private static final Pattern KEY = Pattern.compile(
            "\\s*-----BEGIN ((?:RSA |EC )?PRIVATE KEY)-----\\s+([A-Za-z0-9+/=\\s]+)-----END \\1-----\\s*");

    private Pem() {}

    static void load(KeyStore store, char[] password, byte[] certificates, byte[] key)
            throws GeneralSecurityException, IOException {
        X509Certificate[] chain = CertificateFactory.getInstance("X.509")
                .generateCertificates(new ByteArrayInputStream(certificates)).toArray(new X509Certificate[0]);
        if (chain.length == 0) throw new CertificateException("Empty websocket-cert-file");
        PrivateKey privateKey = decodeKey(key, chain[0].getPublicKey());
        store.load(null, null);
        store.setKeyEntry("indev", privateKey, password, chain);
    }

    private static PrivateKey decodeKey(byte[] pem, PublicKey leaf) throws GeneralSecurityException, IOException {
        Matcher match = KEY.matcher(StandardCharsets.US_ASCII.decode(ByteBuffer.wrap(pem)));
        if (!match.matches()) {
            throw new InvalidKeyException("websocket-key-file must contain one unencrypted PEM private key");
        }
        byte[] raw = Base64.getMimeDecoder().decode(match.group(2));
        byte[] encoded = raw;
        try {
            String format = match.group(1);
            if (!format.equals("PRIVATE KEY")) {
                if (!format.equals(leaf.getAlgorithm() + " PRIVATE KEY")) {
                    throw new InvalidKeyException("PEM private key type does not match the certificate");
                }
                encoded = pkcs8(raw, leaf);
            }
            return KeyFactory.getInstance(leaf.getAlgorithm()).generatePrivate(new PKCS8EncodedKeySpec(encoded));
        } finally {
            Arrays.fill(raw, (byte) 0);
            if (encoded != raw) Arrays.fill(encoded, (byte) 0);
        }
    }

    // Older Certbot versions emit traditional PKCS#1 RSA or SEC1 EC keys. Wrap the
    // unchanged key in a PKCS#8 PrivateKeyInfo so the JDK handles all key parsing.
    private static byte[] pkcs8(byte[] raw, PublicKey leaf) throws GeneralSecurityException, IOException {
        byte[] algorithm;
        if (leaf instanceof ECPublicKey) {
            AlgorithmParameters curve = AlgorithmParameters.getInstance("EC");
            curve.init(((ECPublicKey) leaf).getParams());
            // id-ecPublicKey (1.2.840.10045.2.1) followed by the named curve.
            algorithm = der(0x30, new byte[] {6, 7, 42, -122, 72, -50, 61, 2, 1}, curve.getEncoded());
        } else {
            // rsaEncryption (1.2.840.113549.1.1.1) followed by NULL.
            algorithm = der(0x30, new byte[] {6, 9, 42, -122, 72, -122, -9, 13, 1, 1, 1, 5, 0});
        }
        byte[] octets = der(4, raw);
        try {
            return der(0x30, new byte[] {2, 1, 0}, algorithm, octets);
        } finally {
            Arrays.fill(octets, (byte) 0);
        }
    }

    private static byte[] der(int tag, byte[]... parts) {
        int length = 0;
        for (byte[] part : parts) length += part.length;
        int bits = Integer.SIZE - Integer.numberOfLeadingZeros(length);
        int extra = length < 128 ? 0 : (bits + 7) / 8;
        ByteBuffer out = ByteBuffer.allocate(2 + extra + length);
        out.put((byte) tag).put((byte) (extra == 0 ? length : 0x80 | extra));
        for (int i = extra - 1; i >= 0; i--) out.put((byte) (length >>> (8 * i)));
        for (byte[] part : parts) out.put(part);
        return out.array();
    }
}
