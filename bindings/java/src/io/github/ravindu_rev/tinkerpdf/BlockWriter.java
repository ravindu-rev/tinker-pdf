package io.github.ravindu_rev.tinkerpdf;

import java.io.ByteArrayOutputStream;
import java.lang.foreign.MemorySegment;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.function.BiConsumer;

/** Writes the nodes of a value's block. */
public final class BlockWriter {
    private final ByteArrayOutputStream block = new ByteArrayOutputStream();
    private final List<MemorySegment> objects = new ArrayList<>();
    private final Crossing call;

    BlockWriter(Crossing call) {
        this.call = call;
    }

    /** The objects the block names by their places, each a value. */
    List<MemorySegment> objects() {
        return objects;
    }

    /** A live object, which {@code valueOf} makes a value of; nothing for null. */
    void object(Held held, Native.Function valueOf) {
        if (held == null) {
            nothing();
            return;
        }
        MemorySegment out = call.out(Native.ADDRESS);
        Native.check(valueOf, call.lend(held), out);
        block.write(11);
        number(objects.size());
        number(objects.size() >>> 16);
        objects.add(out.get(Native.ADDRESS, 0));
    }

    byte[] end() {
        return block.toByteArray();
    }

    private void number(int tag, long value) {
        block.write(tag);
        block.writeBytes(ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putLong(value).array());
    }

    private void number(int value) {
        block.write(value);
        block.write(value >>> 8);
    }

    void nothing() {
        block.write(0);
    }

    void bool(boolean value) {
        block.write(value ? 2 : 1);
    }

    void signed(long value) {
        number(3, value);
    }

    /** An unsigned 64-bit integer, its bits in a long. */
    void unsigned(long value) {
        number(4, value);
    }

    /** An unsigned integer of fewer bits: a negative number is refused by the engine, as one. */
    void small(long value) {
        number(value < 0 ? 3 : 4, value);
    }

    void real(double value) {
        number(5, Double.doubleToRawLongBits(value));
    }

    void text(String value) {
        if (value == null) {
            nothing();
            return;
        }
        byte[] bytes = value.getBytes(StandardCharsets.UTF_8);
        number(6, bytes.length);
        block.writeBytes(bytes);
    }

    void data(byte[] value) {
        if (value == null) {
            nothing();
            return;
        }
        number(7, value.length);
        block.writeBytes(value);
    }

    /** {@code value}, or nothing where it is null, which the engine refuses where a value belongs. */
    <T> void option(T value, BiConsumer<BlockWriter, T> write) {
        if (value == null) {
            nothing();
        } else {
            write.accept(this, value);
        }
    }

    void value(Value value) {
        option(value, (w, v) -> v.write(w));
    }

    <T> void list(List<T> all, BiConsumer<BlockWriter, T> write) {
        if (all == null) {
            nothing();
            return;
        }
        parts(all.size());
        for (T one : all) {
            write.accept(this, one);
        }
    }

    /** Begins a list of so many parts. */
    void parts(int count) {
        number(8, count);
    }

    <T, E> void result(Result<T, E> value, BiConsumer<BlockWriter, T> right, BiConsumer<BlockWriter, E> wrong) {
        record(0, value.error() == null ? 0 : 1, 1);
        if (value.error() == null) {
            option(value.ok(), right);
        } else {
            wrong.accept(this, value.error());
        }
    }

    void arm(int of, Enum<?> arm) {
        if (arm == null) {
            nothing();
            return;
        }
        block.write(9);
        number(of);
        number(arm.ordinal());
    }

    /** Begins a record, whose fields follow. */
    void record(int of, int arm, int fields) {
        block.write(10);
        number(of);
        number(arm);
        number(fields);
    }
}
