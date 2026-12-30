package indev.websocket;

import java.io.IOException;
import java.io.OutputStream;
import java.nio.ByteBuffer;

final class WebSocketOutput extends OutputStream {
    private final OutputStream sink;
    private final ByteBuffer header = ByteBuffer.allocate(10);
    private final byte[] single = new byte[1];
    private boolean closed;

    WebSocketOutput(OutputStream sink) {
        this.sink = sink;
    }

    @Override
    public void write(int value) throws IOException {
        single[0] = (byte) value;
        frame(2, single, 0, 1);
    }

    @Override
    public void write(byte[] bytes, int off, int len) throws IOException {
        if (len != 0) frame(2, bytes, off, len);
    }

    // NetworkConnection already buffers writes. Its writer and the reader's pong/close
    // replies share this lock so that a control frame cannot interrupt a binary frame.
    synchronized void frame(int opcode, byte[] bytes, int off, int len) throws IOException {
        if (closed) throw new IOException("WebSocket closed");
        if (opcode == 8) closed = true;
        header.clear();
        header.put((byte) (128 | opcode));
        if (len < 126) header.put((byte) len);
        else if (len <= 65535) header.put((byte) 126).putShort((short) len);
        else header.put((byte) 127).putLong(len);
        sink.write(header.array(), 0, header.position());
        sink.write(bytes, off, len);
    }
}
