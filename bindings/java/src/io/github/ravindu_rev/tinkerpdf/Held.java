package io.github.ravindu_rev.tinkerpdf;

import java.lang.foreign.MemorySegment;

/** What holds a live object of the facade: the engine's own, which a call takes by its pointer. */
abstract class Held {
    Held() {}

    /** The engine's own, or null once it was released, which a call refuses by its name. */
    abstract MemorySegment pointer();
}
