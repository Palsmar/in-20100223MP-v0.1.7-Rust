package indev.websocket;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.net.Socket;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.security.KeyStoreException;
import java.security.MessageDigest;
import java.security.PrivateKey;
import java.security.Signature;
import java.security.cert.Certificate;
import java.security.cert.CertificateException;
import java.security.cert.X509Certificate;
import java.util.Arrays;
import java.util.Enumeration;
import javax.net.ssl.KeyManagerFactory;
import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLSocket;
import javax.net.ssl.SSLSocketFactory;
import net.minecraft.loader.ModLoader;

final class WebSocketTls {
    final int reloadSeconds;
    private final Path chainFile;
    private final Path keyOrStoreFile;
    private volatile SSLSocketFactory factory;
    private final String[] protocols;
    // Only the single reload worker touches these after startup.
    private byte[] fingerprint;
    private boolean failed;

    WebSocketTls(String keystore, String cert, String key, int reloadSeconds)
            throws IOException, GeneralSecurityException {
        if (!keystore.isEmpty() && (!cert.isEmpty() || !key.isEmpty())) {
            throw new IllegalArgumentException("Choose either websocket-keystore or PEM files, not both");
        }
        if (cert.isEmpty() != key.isEmpty()) {
            throw new IllegalArgumentException("Set both websocket-cert-file and websocket-key-file");
        }
        if (reloadSeconds < 1) throw new IllegalArgumentException("websocket-reload-seconds must be positive");
        this.reloadSeconds = reloadSeconds;
        chainFile = cert.isEmpty() ? null : Paths.get(cert);
        keyOrStoreFile = Paths.get(keystore.isEmpty() ? key : keystore);
        // Fail before binding the port, never fall back to plaintext.
        SSLContext context = loadContext();
        factory = context.getSocketFactory();
        protocols = Arrays.stream(context.getDefaultSSLParameters().getProtocols())
                .filter(p -> p.equals("TLSv1.2") || p.equals("TLSv1.3")).toArray(String[]::new);
        if (protocols.length == 0) throw new GeneralSecurityException("WSS requires TLS 1.2 or 1.3");
    }

    SSLSocket handshake(Socket socket) throws IOException {
        // Each connection retains one context, including its session cache, across reloads.
        SSLSocket secure = (SSLSocket) factory.createSocket(socket, socket.getInetAddress().getHostAddress(),
                socket.getPort(), true);
        secure.setUseClientMode(false);
        secure.setEnabledProtocols(protocols);
        secure.startHandshake();
        return secure;
    }

    void reload() {
        try {
            SSLContext next = loadContext();
            if (next != null) {
                factory = next.getSocketFactory();
                ModLoader.log("Reloaded WebSocket TLS certificate for new connections");
            }
            failed = false;
        } catch (IOException | GeneralSecurityException | IllegalArgumentException | SecurityException e) {
            if (!failed) ModLoader.error("WebSocket TLS reload failed; keeping previous certificate and retrying", e);
            failed = true;
        }
    }

    private SSLContext loadContext() throws IOException, GeneralSecurityException {
        // Reopen the configured paths (Certbot swaps symlinks). Hash the exact bytes
        // we parse, so identical timestamps and partial updates cannot hide a change.
        byte[] chain = chainFile == null ? null : Files.readAllBytes(chainFile);
        byte[] secret = Files.readAllBytes(keyOrStoreFile);
        try {
            MessageDigest digest = MessageDigest.getInstance("SHA-256");
            if (chain != null) digest.update(chain);
            byte[] next = digest.digest(secret);
            if (Arrays.equals(fingerprint, next)) return null;
            SSLContext context = createContext(chain, secret);
            fingerprint = next;
            return context;
        } finally {
            Arrays.fill(secret, (byte) 0);
        }
    }

    private static SSLContext createContext(byte[] chain, byte[] secret)
            throws IOException, GeneralSecurityException {
        KeyStore keys = KeyStore.getInstance("PKCS12");
        KeyManagerFactory managers = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm());
        char[] password = chain == null ? storePassword() : new char[0];
        try {
            if (chain == null) keys.load(new ByteArrayInputStream(secret), password);
            else Pem.load(keys, password, chain, secret);
            checkServerKeys(keys, password);
            managers.init(keys, password);
        } finally {
            Arrays.fill(password, '\0');
        }
        SSLContext context = SSLContext.getInstance("TLS");
        context.init(managers.getKeyManagers(), null, null);
        return context;
    }

    private static char[] storePassword() throws KeyStoreException {
        String secret = System.getenv("INDEV_WEBSOCKET_KEYSTORE_PASSWORD");
        if (secret == null || secret.isEmpty()) {
            throw new KeyStoreException("Set INDEV_WEBSOCKET_KEYSTORE_PASSWORD for websocket-keystore");
        }
        return secret.toCharArray();
    }

    private static void checkServerKeys(KeyStore keys, char[] password) throws GeneralSecurityException {
        boolean found = false;
        Enumeration<String> aliases = keys.aliases();
        while (aliases.hasMoreElements()) {
            String alias = aliases.nextElement();
            if (!keys.entryInstanceOf(alias, KeyStore.PrivateKeyEntry.class)) continue;
            Certificate[] chain = keys.getCertificateChain(alias);
            for (int i = 0; i < chain.length; i++) {
                X509Certificate cert = (X509Certificate) chain[i];
                cert.checkValidity();
                if (i + 1 < chain.length) cert.verify(chain[i + 1].getPublicKey());
            }
            // A well-formed key can belong to a different renewal. JSSE otherwise
            // accepts that pair at startup and only fails during client handshakes.
            PrivateKey key = (PrivateKey) keys.getKey(alias, password);
            String algorithm = key.getAlgorithm();
            if (algorithm.equals("RSA") || algorithm.equals("EC")) {
                Signature test = Signature.getInstance(algorithm.equals("RSA") ? "SHA256withRSA" : "SHA256withECDSA");
                test.initSign(key);
                byte[] proof = test.sign();
                test.initVerify(chain[0].getPublicKey());
                if (!test.verify(proof)) throw new CertificateException("Private key does not match certificate");
            }
            found = true;
        }
        if (!found) throw new KeyStoreException("websocket-keystore needs a private key and certificate chain");
    }
}
