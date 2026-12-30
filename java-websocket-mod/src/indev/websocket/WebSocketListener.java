package indev.websocket;

import java.io.IOException;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.util.HashMap;
import java.util.Map;
import java.util.Queue;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.Executors;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.SynchronousQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import net.minecraft.loader.ModLoader;

final class WebSocketListener {
    // The game allows at most 100 players. Include handshaking and pending sockets in the cap.
    private static final int CAPACITY = 128;
    private final ServerSocket server;
    private final WebSocketTls tls;
    private ScheduledExecutorService reloads;
    private final Set<WebSocket> sockets = ConcurrentHashMap.newKeySet();
    private final Set<String> origins;
    private final ThreadPoolExecutor upgrades = new ThreadPoolExecutor(0, 8, 30, TimeUnit.SECONDS,
            new SynchronousQueue<>(), task -> daemon(task, "WebSocket upgrade"));
    final Queue<WebSocket> ready = new ConcurrentLinkedQueue<>();

    WebSocketListener(ServerSocket server, Set<String> origins, WebSocketTls tls) {
        this.server = server;
        this.origins = origins;
        this.tls = tls;
    }

    private static Thread daemon(Runnable task, String name) {
        Thread thread = new Thread(task, name);
        thread.setDaemon(true);
        return thread;
    }

    void start() {
        if (tls != null) {
            reloads = Executors.newSingleThreadScheduledExecutor(task -> daemon(task, "WSS certificate reload"));
            reloads.scheduleWithFixedDelay(tls::reload, tls.reloadSeconds, tls.reloadSeconds, TimeUnit.SECONDS);
        }
        daemon(this::listen, "WebSocket listener").start();
    }

    private void listen() {
        Map<InetAddress, Long> attempts = new HashMap<>();
        while (!server.isClosed()) {
            WebSocket socket;
            try {
                socket = new WebSocket(server.accept());
            } catch (IOException e) {
                if (!server.isClosed()) ModLoader.error("WebSocket accept failed", e);
                break;
            }
            sockets.removeIf(WebSocket::isClosed);
            sockets.add(socket);
            if (server.isClosed() || sockets.size() > CAPACITY || throttled(attempts, socket.getInetAddress())) {
                socket.abort();
                continue;
            }
            try {
                upgrades.execute(() -> upgrade(socket));
            } catch (RejectedExecutionException busy) {
                socket.abort();
            }
        }
    }

    // Match the native listener's five-second retry window and local exception.
    private static boolean throttled(Map<InetAddress, Long> attempts, InetAddress peer) {
        if ("127.0.0.1".equals(peer.getHostAddress())) return false;
        long now = System.nanoTime();
        long window = TimeUnit.SECONDS.toNanos(5);
        if (attempts.size() >= 4096) {
            attempts.values().removeIf(time -> now - time >= window);
            if (attempts.size() >= 4096) return true;
        }
        Long previous = attempts.put(peer, now);
        return previous != null && now - previous < window;
    }

    private void upgrade(WebSocket socket) {
        try {
            if (socket.upgrade(origins, tls)) {
                ready.add(socket);
                return;
            }
        } catch (IOException e) {
            // Client disconnected or timed out before completing the upgrade.
        }
        socket.abort();
    }

    void stopListening() {
        if (reloads != null) reloads.shutdownNow();
        try {
            server.close();
        } catch (IOException e) {
            ModLoader.error("Failed to close WebSocket listener", e);
        }
        upgrades.shutdownNow();
        sockets.forEach(WebSocket::abort);
        ready.clear();
    }
}
