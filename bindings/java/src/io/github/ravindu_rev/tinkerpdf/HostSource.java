package io.github.ravindu_rev.tinkerpdf;

import static io.github.ravindu_rev.tinkerpdf.Native.ADDRESS;
import static io.github.ravindu_rev.tinkerpdf.Native.BYTE;
import static io.github.ravindu_rev.tinkerpdf.Native.LONG;

import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicLong;

/**
 * The engine's side of a {@link Source}: {@code TpdfSourceVtable}, whose
 * context is the number the source is kept under until its {@code free}. An
 * exception that left a callback would end the process, so none does.
 */
final class HostSource {
    private static final Map<Long, Source> KEPT = new ConcurrentHashMap<>();
    private static final AtomicLong NEXT = new AtomicLong(1);

    /** One for every source, its three upcall stubs the process's own. */
    static final MemorySegment VTABLE = vtable();

    private HostSource() {
    }

    /**
     * The context of {@code source}, which the engine owns with the call it is
     * handed to: it calls {@code free} when nothing over the source is left, or
     * before that call returns where it is refused.
     */
    static MemorySegment context(Source source) {
        long number = NEXT.getAndIncrement();
        KEPT.put(number, source);
        return MemorySegment.ofAddress(number);
    }

    static ByteSource held(Source source) {
        try (Arena arena = Arena.ofConfined()) {
            MemorySegment out = Native.slot(arena, ADDRESS);
            Native.check(Native.tpdf_byte_source_new, VTABLE, context(source), out);
            return ByteSource.own(out.get(ADDRESS, 0));
        }
    }

    private static MemorySegment vtable() {
        MemorySegment vtable = Arena.global().allocate(Native.VTABLE);
        vtable.set(ADDRESS, 0, stub("length", LONG, ADDRESS));
        vtable.set(ADDRESS, 8, stub("read", LONG, ADDRESS, LONG, ADDRESS, LONG));
        vtable.set(ADDRESS, 16, stub("free", null, ADDRESS));
        return vtable;
    }

    /** The stub of the method below of that name; one without a result has {@code null} for it. */
    private static MemorySegment stub(String name, MemoryLayout result, MemoryLayout... arguments) {
        FunctionDescriptor function = result == null
                ? FunctionDescriptor.ofVoid(arguments)
                : FunctionDescriptor.of(result, arguments);
        MethodType type = function.toMethodType();
        try {
            return Native.LINKER.upcallStub(
                    MethodHandles.lookup().findStatic(HostSource.class, name, type), function, Arena.global());
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    private static long length(MemorySegment context) {
        try {
            return KEPT.get(context.address()).length();
        } catch (RuntimeException e) {
            return 0;
        }
    }

    private static long read(MemorySegment context, long offset, MemorySegment out, long capacity) {
        try {
            byte[] into = new byte[(int) Math.min(capacity, Integer.MAX_VALUE)];
            int wrote = KEPT.get(context.address()).readAt(offset, into);
            if (wrote > 0) {
                MemorySegment.copy(into, 0, out.reinterpret(capacity), BYTE, 0, wrote);
            }
            return wrote;
        } catch (RuntimeException e) {
            return -1;
        }
    }

    private static void free(MemorySegment context) {
        KEPT.remove(context.address());
    }
}
