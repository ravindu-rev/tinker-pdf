package io.github.ravindu_rev.tinkerpdf;

import java.lang.foreign.MemorySegment;
import java.lang.ref.Cleaner;

/** A live object of the facade, released once: by {@link #close}, or by the garbage collector where nobody did. */
abstract class Live extends Held implements AutoCloseable {
    private static final Cleaner CLEANER = Cleaner.create();

    private final Release release;
    private final Cleaner.Cleanable cleanable;

    Live(MemorySegment pointer, Native.Function free) {
        release = new Release(pointer, free);
        cleanable = CLEANER.register(this, release);
    }

    @Override
    MemorySegment pointer() {
        return release.pointer;
    }

    /** Releases it. A second call does nothing. */
    @Override
    public void close() {
        cleanable.clean();
    }

    /** What releases the engine's own, which must not hold the object it is of. */
    private static final class Release implements Runnable {
        private volatile MemorySegment pointer;
        private final Native.Function free;

        Release(MemorySegment pointer, Native.Function free) {
            this.pointer = pointer;
            this.free = free;
        }

        @Override
        public void run() {
            MemorySegment own = pointer;
            pointer = null;
            Native.call(free, own);
        }
    }
}
