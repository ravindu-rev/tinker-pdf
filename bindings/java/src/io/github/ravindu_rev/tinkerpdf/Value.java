package io.github.ravindu_rev.tinkerpdf;

import static io.github.ravindu_rev.tinkerpdf.Native.ADDRESS;

import java.lang.foreign.MemorySegment;

/**
 * A value of the facade: a record, or an arm of an enum that carries
 * something. It crosses the C ABI whole, in one block of bytes, whose form is
 * the table of {@code docs/design/bindings-write.md}, <i>Values</i>.
 */
public interface Value {
    /** Writes the value's nodes, which a call that takes it does. */
    void write(BlockWriter writer);

    /**
     * The value as text, every byte of it specified and the same in every
     * language: {@code docs/design/bindings-write.md}, <i>Parity scripts</i>.
     */
    default String show() {
        try (Crossing call = new Crossing()) {
            MemorySegment out = call.out(ADDRESS);
            Native.check(Native.tpdf_value_show, call.value(this::write), out);
            return Native.takeString(out);
        }
    }
}
