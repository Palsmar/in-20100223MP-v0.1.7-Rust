package indev.websocket;

import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;

// A protocol packet can span frames or messages, and a message may contain many packets.
final class WebSocketInput extends InputStream {
    private static final int MAX_MESSAGE = 1 << 20;
    private final DataInputStream source;
    private final WebSocketOutput output;
    private final byte[] mask = new byte[4];
    private final byte[] control = new byte[125];
    private int maskOffset;
    private int remaining;
    private boolean fragmented;
    private int messageSize;
    private boolean ended;

    WebSocketInput(DataInputStream source, WebSocketOutput output) {
        this.source = source;
        this.output = output;
    }

    @Override
    public int read() throws IOException {
        if (!dataAvailable()) return -1;
        remaining--;
        return source.readUnsignedByte() ^ (mask[maskOffset++ & 3] & 255);
    }

    @Override
    public int read(byte[] bytes, int off, int len) throws IOException {
        if (off < 0 || len < 0 || len > bytes.length - off) throw new IndexOutOfBoundsException();
        if (len == 0) return 0;
        if (!dataAvailable()) return -1;
        int n = source.read(bytes, off, Math.min(len, remaining));
        if (n < 0) return -1;
        for (int i = off; i < off + n; i++) bytes[i] ^= mask[maskOffset++ & 3];
        remaining -= n;
        return n;
    }

    private boolean dataAvailable() throws IOException {
        while (remaining == 0 && !ended) {
            int first = source.readUnsignedByte();
            int second = source.readUnsignedByte();
            boolean fin = (first & 128) != 0;
            int opcode = first & 15;
            int size = second & 127;
            if ((first & 112) != 0 || (second & 128) == 0) return fail(1002);
            if (opcode >= 8 && (!fin || size > 125)) return fail(1002);
            long length = size;
            if (size == 126) {
                length = source.readUnsignedShort();
                if (length < 126) return fail(1002);
            } else if (size == 127) {
                length = source.readLong();
                if (length < 65536) return fail(1002);
            }
            if (opcode >= 8) {
                if (opcode > 10) return fail(1002);
                source.readFully(mask);
                source.readFully(control, 0, size);
                for (int i = 0; i < size; i++) control[i] ^= mask[i & 3];
                if (opcode == 8) return receiveClose(size);
                if (opcode == 9) output.frame(10, control, 0, size);
                continue;
            }
            if (opcode > 2 || (opcode == 0) != fragmented) return fail(1002);
            if (opcode == 1) return fail(1003);
            if (length > MAX_MESSAGE - messageSize) return fail(1009);
            remaining = (int) length;
            fragmented = !fin;
            messageSize = fin ? 0 : messageSize + remaining;
            source.readFully(mask);
            maskOffset = 0;
        }
        return !ended;
    }

    private boolean receiveClose(int size) throws IOException {
        if (size == 1) return fail(1002);
        if (size >= 2) {
            int code = ((control[0] & 255) << 8) | (control[1] & 255);
            if (code < 1000 || (code >= 1004 && code <= 1006)
                    || (code >= 1015 && code < 3000) || code >= 5000) return fail(1002);
            try {
                StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(control, 2, size - 2));
            } catch (CharacterCodingException e) {
                return fail(1007);
            }
        }
        ended = true;
        output.frame(8, control, 0, size);
        return false;
    }

    private boolean fail(int code) throws IOException {
        ended = true;
        control[0] = (byte) (code >> 8);
        control[1] = (byte) code;
        output.frame(8, control, 0, 2);
        return false;
    }

    @Override
    public void close() throws IOException {
        // NetworkConnection closes input first. Release a blocked writer before it joins.
        source.close();
    }
}
