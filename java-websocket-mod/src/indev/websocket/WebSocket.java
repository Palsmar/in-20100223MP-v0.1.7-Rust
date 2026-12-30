package indev.websocket;

import java.io.BufferedInputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.Socket;
import java.net.SocketAddress;
import java.net.SocketException;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Base64;
import java.util.HashMap;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.TimeUnit;
import java.util.regex.Pattern;

final class WebSocket extends Socket {
    private static final String GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
    private static final Pattern HEADER_NAME = Pattern.compile("[!#$%&'*+.^_`|~0-9A-Za-z-]+");
    private volatile Socket transport;
    private WebSocketInput input;
    private WebSocketOutput output;

    WebSocket(Socket transport) {
        this.transport = transport;
    }

    // NetworkConnection expects a Socket. Keep its peer identity and TCP settings on
    // the actual accepted socket, whether it is plain TCP or an SSLSocket.
    @Override public InetAddress getInetAddress() { return transport.getInetAddress(); }
    @Override public SocketAddress getRemoteSocketAddress() { return transport.getRemoteSocketAddress(); }
    @Override public void setTcpNoDelay(boolean on) throws SocketException { transport.setTcpNoDelay(on); }
    @Override public void setSoTimeout(int ms) throws SocketException { transport.setSoTimeout(ms); }
    @Override public void setTrafficClass(int tc) throws SocketException { transport.setTrafficClass(tc); }
    @Override public void setKeepAlive(boolean on) throws SocketException { transport.setKeepAlive(on); }
    @Override public void setReuseAddress(boolean on) throws SocketException { transport.setReuseAddress(on); }
    @Override public boolean isClosed() { return transport.isClosed(); }
    @Override public void close() throws IOException { transport.close(); }
    @Override public InputStream getInputStream() { return input; }
    @Override public OutputStream getOutputStream() { return output; }

    void abort() {
        try {
            close();
        } catch (IOException ignored) {
            // No further I/O after teardown.
        }
    }

    boolean upgrade(Set<String> origins, WebSocketTls tls) throws IOException {
        // Both handshakes run on the bounded upgrade pool, never on the accept or game thread.
        setSoTimeout(5000);
        if (tls != null) transport = tls.handshake(transport);
        // Reuse this buffer for frames: a client can send data immediately after the headers.
        DataInputStream source = new DataInputStream(new BufferedInputStream(transport.getInputStream()));
        OutputStream sink = transport.getOutputStream();
        Map<String, String> headers = readRequest(source);
        if (headers == null || headers.getOrDefault("host", "").isEmpty()
                || !hasToken(headers.get("connection"), "upgrade")
                || !hasToken(headers.get("upgrade"), "websocket")
                || !validKey(headers.get("sec-websocket-key"))) {
            return reject(sink, "400 Bad Request");
        }
        if (!"13".equals(headers.get("sec-websocket-version"))) {
            return reject(sink, "426 Upgrade Required\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13");
        }
        if (!origins.contains(headers.get("origin"))) return reject(sink, "403 Forbidden");

        String accept = acceptKey(headers.get("sec-websocket-key"));
        sink.write(("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                + "Sec-WebSocket-Accept: " + accept + "\r\n\r\n").getBytes(StandardCharsets.US_ASCII));
        output = new WebSocketOutput(sink);
        input = new WebSocketInput(source, output);
        return true;
    }

    private static Map<String, String> readRequest(DataInputStream source) throws IOException {
        long start = System.nanoTime();
        byte[] bytes = new byte[8192];
        int end = 0;
        for (int i = 0; i < bytes.length; i++) {
            if (System.nanoTime() - start > TimeUnit.SECONDS.toNanos(5)) return null;
            int value = source.readUnsignedByte();
            if ((value < 32 && value != '\r' && value != '\n' && value != '\t') || value > 126) return null;
            bytes[i] = (byte) value;
            end = (end << 8) | value;
            if (end != 0x0d0a0d0a) continue;
            String[] lines = new String(bytes, 0, i + 1, StandardCharsets.US_ASCII).split("\r\n");
            if (lines.length == 0 || !lines[0].matches("GET /[!-~]* HTTP/1\\.1")) return null;
            Map<String, String> headers = new HashMap<>();
            for (int j = 1; j < lines.length; j++) {
                String line = lines[j];
                int colon = line.indexOf(':');
                if (colon < 1 || line.indexOf('\r') >= 0 || line.indexOf('\n') >= 0) return null;
                String key = line.substring(0, colon).toLowerCase(Locale.ROOT);
                if (!HEADER_NAME.matcher(key).matches()) return null;
                if (headers.put(key, line.substring(colon + 1).trim()) != null) return null;
            }
            return headers;
        }
        return null;
    }

    private static boolean hasToken(String value, String expected) {
        if (value == null) return false;
        for (String token : value.split(",")) {
            if (expected.equalsIgnoreCase(token.trim())) return true;
        }
        return false;
    }

    private static boolean validKey(String key) {
        try {
            return key != null && key.length() == 24 && Base64.getDecoder().decode(key).length == 16;
        } catch (IllegalArgumentException invalid) {
            return false;
        }
    }

    private static String acceptKey(String key) {
        try {
            MessageDigest sha1 = MessageDigest.getInstance("SHA-1");
            return Base64.getEncoder().encodeToString(sha1.digest((key + GUID).getBytes(StandardCharsets.US_ASCII)));
        } catch (NoSuchAlgorithmException e) {
            throw new AssertionError(e); // SHA-1 is required by the Java platform and RFC 6455.
        }
    }

    private static boolean reject(OutputStream sink, String status) throws IOException {
        sink.write(("HTTP/1.1 " + status + "\r\nConnection: close\r\nContent-Length: 0\r\n\r\n")
                .getBytes(StandardCharsets.US_ASCII));
        return false;
    }
}
