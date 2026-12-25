package io.github.ravindu_rev.tinkerpdf;

import static io.github.ravindu_rev.tinkerpdf.Native.ADDRESS;
import static io.github.ravindu_rev.tinkerpdf.Native.BYTE;
import static io.github.ravindu_rev.tinkerpdf.Native.LONG;

import java.lang.foreign.Arena;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;
import java.util.function.Function;

/** What one call hands in and is answered in, freed when it is over. */
final class Crossing implements AutoCloseable {
    private final Arena arena = Arena.ofConfined();
    private final List<MemorySegment> values = new ArrayList<>();

    /** A zeroed place for an answer. */
    MemorySegment out(MemoryLayout layout) {
        return Native.slot(arena, layout);
    }

    /** What {@code write} writes, as the engine's own value. */
    MemorySegment value(Consumer<BlockWriter> write) {
        BlockWriter writer = new BlockWriter();
        write.accept(writer);
        byte[] block = writer.end();
        MemorySegment out = out(ADDRESS);
        Native.check(Native.tpdf_value_decode, Native.bytes(arena, block), (long) block.length, out);
        MemorySegment value = out.get(ADDRESS, 0);
        values.add(value);
        return value;
    }

    /** A value that may be left out: a null pointer for null. */
    <T> MemorySegment optional(T value, Function<T, Consumer<BlockWriter>> write) {
        return value == null ? MemorySegment.NULL : value(write.apply(value));
    }

    /** Text for C, where a null byte ends one, so a text that holds one is refused. */
    MemorySegment text(String name, String text) {
        if (text == null) {
            return MemorySegment.NULL;
        }
        if (text.indexOf('\0') >= 0) {
            throw new IllegalArgumentException(name + " holds a null character");
        }
        return Native.cString(arena, text);
    }

    /** Bytes, a null pointer where they are left out. */
    MemorySegment bytes(byte[] data) {
        return data == null ? MemorySegment.NULL : Native.bytes(arena, data);
    }

    /** How long bytes are that may be left out. */
    static long length(byte[] data) {
        return data == null ? 0 : data.length;
    }

    /** {@code value}, which is one an unsigned type of the C ABI holds, up to {@code most}. */
    static long unsigned(String name, long value, long most) {
        if (value < 0 || value > most) {
            throw new IllegalArgumentException(name + " is " + value + ", which is not from 0 to " + most);
        }
        return value;
    }

    /** {@code value}, which is one a signed type of the C ABI holds. */
    static int signed(String name, int value, int least, int most) {
        if (value < least || value > most) {
            throw new IllegalArgumentException(name + " is " + value + ", which is not from " + least + " to " + most);
        }
        return value;
    }

    /** The value a call wrote to {@code out}, freed, as {@code read} reads it. */
    <T> T take(MemorySegment out, Function<BlockReader, T> read) {
        MemorySegment value = out.get(ADDRESS, 0);
        MemorySegment buffer = out(ADDRESS);
        try {
            Native.check(Native.tpdf_value_encode, value, buffer);
        } finally {
            Native.call(Native.tpdf_value_free, value);
        }
        return read.apply(new BlockReader(Native.takeBuffer(buffer.get(ADDRESS, 0))));
    }

    /** The same, null where the call wrote a null pointer. */
    <T> T takeOptional(MemorySegment out, Function<BlockReader, T> read) {
        return Native.isNull(out.get(ADDRESS, 0)) ? null : take(out, read);
    }

    /** A constant's bytes, which the engine lends for ever, copied. */
    static byte[] lent(Native.Function constant) {
        try (Arena arena = Arena.ofConfined()) {
            MemorySegment length = Native.slot(arena, LONG);
            MemorySegment data = (MemorySegment) Native.call(constant, length);
            return data.reinterpret(length.get(LONG, 0)).toArray(BYTE);
        }
    }

    static String lentText(Native.Function constant) {
        return new String(lent(constant), StandardCharsets.UTF_8);
    }

    /** A constant that is a value. */
    static <T> T constant(Native.Function constant, Function<BlockReader, T> read) {
        try (Crossing call = new Crossing()) {
            MemorySegment out = call.out(ADDRESS);
            Native.check(constant, out);
            return call.take(out, read);
        }
    }

    @Override
    public void close() {
        for (MemorySegment value : values) {
            Native.call(Native.tpdf_value_free, value);
        }
        arena.close();
    }
}
