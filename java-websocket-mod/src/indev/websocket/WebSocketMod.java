package indev.websocket;

import java.io.IOException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.security.GeneralSecurityException;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Iterator;
import java.util.Map;
import java.util.Set;
import net.minecraft.loader.ModContainer;
import net.minecraft.loader.ModInitializer;
import net.minecraft.loader.ModLoader;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.PropertyManager;
import net.minecraft.server.loader.events.ServerStartedListener;
import net.minecraft.server.loader.events.ServerStoppingListener;
import net.minecraft.server.loader.events.ServerTickListener;
import net.minecraft.server.network.ClientConnection;
import net.minecraft.server.network.PendingConnection;

public final class WebSocketMod implements ModInitializer, ServerStartedListener,
        ServerTickListener, ServerStoppingListener {
    private static final String DEFAULT_ORIGINS = "http://127.0.0.1:8080,http://localhost:8080";
    private final Map<WebSocket, PendingConnection> pending = new HashMap<>();
    private WebSocketListener listener;

    @Override
    public void onInitialize(ModContainer mod) {
        ModLoader.register(this);
    }

    @Override
    public void onServerStarted(MinecraftServer server) {
        PropertyManager properties = server.property;
        String host = properties.getStringProperty("server-ip", "");
        int port = properties.getIntProperty("websocket-port", 25566);
        String keystore = properties.getStringProperty("websocket-keystore", "").trim();
        String cert = properties.getStringProperty("websocket-cert-file", "").trim();
        String key = properties.getStringProperty("websocket-key-file", "").trim();
        Set<String> origins = new HashSet<>();
        for (String value : properties.getStringProperty("websocket-origins", DEFAULT_ORIGINS).split(",")) {
            String origin = value.trim();
            if (!origin.isEmpty()) origins.add(origin);
        }
        if (port == 0) return;
        boolean secure = !keystore.isEmpty() || !cert.isEmpty() || !key.isEmpty();
        String protocol = secure ? "Secure WebSocket (WSS)" : "WebSocket";
        try {
            InetAddress address = host.isEmpty() ? null : InetAddress.getByName(host);
            WebSocketTls tls = secure ? new WebSocketTls(keystore, cert, key,
                    properties.getIntProperty("websocket-reload-seconds", 60)) : null;
            ServerSocket socket = new ServerSocket(port, 0, address);
            listener = new WebSocketListener(socket, origins, tls);
            listener.start();
            ModLoader.log(protocol + " listening on " + socket.getLocalSocketAddress());
        } catch (IOException | GeneralSecurityException | IllegalArgumentException e) {
            ModLoader.error("Cannot start " + protocol + " listener; native TCP is still available", e);
        }
    }

    // Native admission also considers server.clients. Count peers by IP, not the ephemeral port.
    private boolean atLimit(MinecraftServer server, InetAddress address) {
        int connections = 0;
        for (ClientConnection client : server.clients) {
            if (client.connectionClosed) continue;
            InetSocketAddress peer = (InetSocketAddress) client.netConnection.getRemoteAddress();
            if (address.equals(peer.getAddress())) connections++;
        }
        for (Map.Entry<WebSocket, PendingConnection> entry : pending.entrySet()) {
            // A login waiting for its level is already included in server.clients.
            if (!entry.getValue().finishedProcessing && address.equals(entry.getKey().getInetAddress())) {
                connections++;
            }
        }
        return connections >= server.numConnections;
    }

    @Override
    public void onServerTick(MinecraftServer server) {
        if (listener == null) return;
        for (int i = 0; i < 8; i++) {
            WebSocket socket = listener.ready.poll();
            if (socket == null) break;
            if (atLimit(server, socket.getInetAddress())) {
                socket.abort();
                continue;
            }
            try {
                pending.put(socket, new PendingConnection(server, socket, "WebSocket " + socket.getRemoteSocketAddress()));
            } catch (IOException e) {
                socket.abort();
            }
        }

        // The native accept queue is private. Drive login on the server thread.
        Iterator<Map.Entry<WebSocket, PendingConnection>> it = pending.entrySet().iterator();
        while (it.hasNext()) {
            Map.Entry<WebSocket, PendingConnection> entry = it.next();
            if (tickLogin(server, entry.getKey(), entry.getValue())) it.remove();
        }
    }

    private boolean tickLogin(MinecraftServer server, WebSocket socket, PendingConnection login) {
        if (!login.finishedProcessing) {
            if (socket.isClosed()) return true;
            try {
                login.tryLogin();
            } catch (RuntimeException e) {
                ModLoader.error("WebSocket login failed", e);
                login.kickUser("Internal server error");
            }
            login.netConnection.interrupt();
            if (!login.finishedProcessing) return false;
        }

        ClientConnection client = server.connections.get(login.netConnection);
        if (client == null) {
            // kickUser queues a disconnect but doesn't close an unregistered socket.
            if (!socket.isClosed()) login.netConnection.closeConnection();
            return true;
        }
        if (client.finishedLoading) return true;
        if (!socket.isClosed() && !client.connectionClosed) return false;

        // PendingConnection reserves a slot before level compression. ServerConnection
        // only starts tracking disconnects after loadLevel. A cancelled join in between
        // must release the reservation without saving an uninitialized player.
        server.connections.remove(login.netConnection);
        server.clients.remove(client);
        return true;
    }

    @Override
    public void onServerStopping(MinecraftServer server) {
        if (listener != null) {
            listener.stopListening();
            listener = null;
            pending.clear();
        }
    }
}
