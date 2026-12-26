package io.github.ravindu_rev.tinkerpdf;

/**
 * A document's bytes on demand: {@code TpdfSourceVtable}, for
 * {@link Document#openStreaming}.
 *
 * <p>The engine may call it from whatever thread is working, and from several
 * at once, so an implementation must be safe for concurrent use. One that
 * throws has not the range it was asked for.
 */
public interface Source {
    /** The document's total length, fixed for the life of the source. */
    long length();

    /**
     * Writes up to {@code into.length} bytes from {@code offset} and returns
     * how many it wrote, or a negative number to say the range is not here:
     * the call that needed it fails with {@code SOURCE_MISS}, naming the range,
     * and the caller fetches it and asks again.
     */
    int readAt(long offset, byte[] into);

    /**
     * This source as the engine has one, for every call that takes a
     * {@link ByteSource}: one that counts what is asked of it, for one.
     */
    default ByteSource asByteSource() {
        return HostSource.held(this);
    }
}
