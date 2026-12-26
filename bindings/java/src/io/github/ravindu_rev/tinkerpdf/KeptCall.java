package io.github.ravindu_rev.tinkerpdf;

import static io.github.ravindu_rev.tinkerpdf.Native.ADDRESS;

import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.MemorySegment;
import java.lang.invoke.MethodHandles;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicLong;
import java.util.function.Consumer;
import java.util.function.Function;

/**
 * A function of the caller's that the engine keeps, and may call from any thread until it lets go of it, whose context
 * is the number it is kept under until then. Nothing thrown crosses into the engine, and nobody is there to be thrown
 * it: a function that throws has answered nothing.
 */
final class KeptCall {
    private static final Map<Long, Function<BlockReader, Consumer<BlockWriter>>> KEPT = new ConcurrentHashMap<>();
    private static final AtomicLong NEXT = new AtomicLong(1);

    /** One for every function, the process's own, and what lets go of any. */
    static final MemorySegment FUNCTION = stub("ran", FunctionDescriptor.of(ADDRESS, ADDRESS, ADDRESS));

    static final MemorySegment FREE = stub("letGo", FunctionDescriptor.ofVoid(ADDRESS));

    private KeptCall() {}

    /** The context of {@code own}, which {@code run} calls: the engine's with the call it is handed to. */
    static MemorySegment context(Object own, Function<BlockReader, Consumer<BlockWriter>> run) {
        Objects.requireNonNull(own);
        long number = NEXT.getAndIncrement();
        KEPT.put(number, run);
        return MemorySegment.ofAddress(number);
    }

    private static MemorySegment stub(String name, FunctionDescriptor own) {
        try {
            return Native.LINKER.upcallStub(
                    MethodHandles.lookup().findStatic(KeptCall.class, name, own.toMethodType()), own, Arena.global());
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    private static MemorySegment ran(MemorySegment context, MemorySegment args) {
        try (Arena arena = Arena.ofConfined()) {
            MemorySegment buffer = Native.slot(arena, ADDRESS);
            Native.check(Native.tpdf_value_encode, args, buffer);
            BlockReader reader = new BlockReader(Native.takeBuffer(buffer.get(ADDRESS, 0)), args);
            Consumer<BlockWriter> write = KEPT.get(context.address()).apply(reader);
            return write == null ? MemorySegment.NULL : Crossing.made(write);
        } catch (Throwable e) {
            return MemorySegment.NULL;
        }
    }

    private static void letGo(MemorySegment context) {
        KEPT.remove(context.address());
    }
}
