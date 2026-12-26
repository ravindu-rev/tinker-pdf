package io.github.ravindu_rev.tinkerpdf;

import static io.github.ravindu_rev.tinkerpdf.Native.ADDRESS;

import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.MemorySegment;
import java.lang.invoke.MethodHandles;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Consumer;
import java.util.function.Function;

/**
 * A function of the caller's as the engine calls one, whose context is the number it is kept under for as long as the
 * call it is handed to runs. Nothing thrown crosses into the engine: the first is kept, the function is not called
 * again, and the call throws it when it is over.
 */
final class HostCall implements AutoCloseable {
    private static final Map<Long, HostCall> KEPT = new ConcurrentHashMap<>();
    private static final AtomicLong NEXT = new AtomicLong(1);

    /** One for every function, the process's own. */
    static final MemorySegment FUNCTION = function();

    private final Function<BlockReader, Consumer<BlockWriter>> run;
    private final long number = NEXT.getAndIncrement();
    private final AtomicReference<Throwable> thrown = new AtomicReference<>();

    HostCall(Function<BlockReader, Consumer<BlockWriter>> run) {
        this.run = run;
        KEPT.put(number, this);
    }

    MemorySegment context() {
        return MemorySegment.ofAddress(number);
    }

    /** What it threw is unchecked, since no interface of a function's throws anything else. */
    void rethrow() {
        if (thrown.get() instanceof Error error) {
            throw error;
        }
        if (thrown.get() instanceof RuntimeException exception) {
            throw exception;
        }
    }

    private static MemorySegment function() {
        FunctionDescriptor own = FunctionDescriptor.of(ADDRESS, ADDRESS, ADDRESS);
        try {
            return Native.LINKER.upcallStub(
                    MethodHandles.lookup().findStatic(HostCall.class, "ran", own.toMethodType()), own, Arena.global());
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    private static MemorySegment ran(MemorySegment context, MemorySegment args) {
        HostCall own = KEPT.get(context.address());
        if (own == null || own.thrown.get() != null) {
            return MemorySegment.NULL;
        }
        try (Arena arena = Arena.ofConfined()) {
            MemorySegment buffer = Native.slot(arena, ADDRESS);
            Native.check(Native.tpdf_value_encode, args, buffer);
            Consumer<BlockWriter> write =
                    own.run.apply(new BlockReader(Native.takeBuffer(buffer.get(ADDRESS, 0)), args));
            return write == null ? MemorySegment.NULL : Crossing.made(write);
        } catch (Throwable e) {
            own.thrown.compareAndSet(null, e);
            return MemorySegment.NULL;
        }
    }

    @Override
    public void close() {
        KEPT.remove(number);
    }
}
