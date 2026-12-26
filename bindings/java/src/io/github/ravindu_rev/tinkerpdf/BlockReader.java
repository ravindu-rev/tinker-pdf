package io.github.ravindu_rev.tinkerpdf;

import java.lang.foreign.MemorySegment;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.function.Function;

/** Reads the nodes of a value's block, each as what its place holds. */
public final class BlockReader {
    private final ByteBuffer block;
    private final MemorySegment value;

    BlockReader(byte[] block, MemorySegment value) {
        this.block = ByteBuffer.wrap(block).order(ByteOrder.LITTLE_ENDIAN);
        this.value = value;
    }

    /** The type of the next node, an arm or a record, which is not passed. */
    int type() {
        byte tag = block.get(block.position());
        if (tag != 9 && tag != 10) {
            throw wrong("a type", tag);
        }
        return Short.toUnsignedInt(block.getShort(block.position() + 1));
    }

    /** The live object the next node is, taken out of the value. */
    MemorySegment object(Native.Function take) {
        tagged(11, "an object");
        int place = block.getInt();
        try (Crossing call = new Crossing()) {
            MemorySegment out = call.out(Native.ADDRESS);
            Native.check(take, value, place, out);
            return out.get(Native.ADDRESS, 0);
        }
    }

    private IllegalStateException wrong(String wanted, byte tag) {
        return new IllegalStateException("the engine's value has tag " + tag + " at byte " + (block.position() - 1)
                + ", where " + wanted + " belongs");
    }

    private void tagged(int tag, String wanted) {
        byte found = block.get();
        if (found != tag) {
            throw wrong(wanted, found);
        }
    }

    private int count() {
        return Math.toIntExact(block.getLong());
    }

    private byte[] bytes() {
        byte[] bytes = new byte[count()];
        block.get(bytes);
        return bytes;
    }

    boolean bool() {
        byte tag = block.get();
        if (tag != 1 && tag != 2) {
            throw wrong("a boolean", tag);
        }
        return tag == 2;
    }

    long signed() {
        tagged(3, "a signed integer");
        return block.getLong();
    }

    /** An unsigned integer, its 64 bits in a long. */
    long unsigned() {
        tagged(4, "an unsigned integer");
        return block.getLong();
    }

    double real() {
        tagged(5, "a number");
        return block.getDouble();
    }

    String text() {
        tagged(6, "text");
        return new String(bytes(), StandardCharsets.UTF_8);
    }

    byte[] data() {
        tagged(7, "bytes");
        return bytes();
    }

    /** Whether the next node is nothing, which is passed. */
    private boolean nothing() {
        if (block.get(block.position()) != 0) {
            return false;
        }
        block.get();
        return true;
    }

    <T> T option(Function<BlockReader, T> read) {
        return nothing() ? null : read.apply(this);
    }

    <T> List<T> list(Function<BlockReader, T> read) {
        tagged(8, "a list");
        int count = count();
        List<T> all = new ArrayList<>(Math.min(count, block.remaining()));
        for (int i = 0; i < count; i++) {
            all.add(read.apply(this));
        }
        return Collections.unmodifiableList(all);
    }

    /** A list of as many parts as {@code read} reads. */
    <T> T parts(int count, Function<BlockReader, T> read) {
        tagged(8, "a list");
        int found = count();
        if (found != count) {
            throw new IllegalStateException(
                    "the engine's value has " + found + " parts, where " + count + " belong");
        }
        return read.apply(this);
    }

    <T, E> Result<T, E> result(Function<BlockReader, T> right, Function<BlockReader, E> wrong) {
        tagged(10, "a record");
        ofType(0);
        int arm = Short.toUnsignedInt(block.getShort());
        block.getShort();
        return arm == 0 ? new Result<>(right.apply(this), null) : new Result<>(null, wrong.apply(this));
    }

    /** The arm of the enum numbered {@code of}, one of {@code arms}. */
    <T> T arm(int of, T[] arms) {
        tagged(9, "an arm of an enum");
        ofType(of);
        int arm = Short.toUnsignedInt(block.getShort());
        if (arm >= arms.length) {
            throw unknown("the enum numbered " + of, arm);
        }
        return arms[arm];
    }

    private void ofType(int of) {
        int found = Short.toUnsignedInt(block.getShort());
        if (found != of) {
            throw new IllegalStateException("the engine's value is of type " + found + ", where " + of + " belongs");
        }
    }

    /** The arm a record of the type numbered {@code of} is; {@link #fields} follows. */
    int record(int of) {
        tagged(10, "a record");
        ofType(of);
        return Short.toUnsignedInt(block.getShort());
    }

    /** How many fields a record has beyond the {@code known} ones, which a newer engine's ends in. */
    int more(int known) {
        return Short.toUnsignedInt(block.getShort()) - known;
    }

    /** {@code value}, with the {@code more} fields after it passed. */
    <T> T done(int more, T value) {
        for (int i = 0; i < more; i++) {
            skip();
        }
        return value;
    }

    static IllegalStateException unknown(String type, int arm) {
        return new IllegalStateException(
                "the engine's value is arm " + arm + " of " + type + ", which this build does not know");
    }

    private void skip() {
        // A list's and a record's nodes are counted when they are met.
        for (long left = 1; left > 0; left--) {
            byte tag = block.get();
            switch (tag) {
                case 0, 1, 2 -> {}
                case 3, 4, 5 -> block.getLong();
                case 6, 7 -> bytes();
                case 8 -> left += block.getLong();
                case 9, 11 -> block.getInt();
                case 10 -> {
                    block.getInt();
                    left += Short.toUnsignedInt(block.getShort());
                }
                default -> throw wrong("a node", tag);
            }
        }
    }
}
