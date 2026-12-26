package io.github.ravindu_rev.tinkerpdf;

import java.util.Iterator;
import java.util.NoSuchElementException;
import java.util.function.Supplier;

/** What is left of an object that hands out one thing after another, by its call that does, null when it is over. */
final class Steps<T> implements Iterator<T> {
    private final Supplier<T> step;
    private T next;
    private boolean over;

    Steps(Supplier<T> step) {
        this.step = step;
    }

    @Override
    public boolean hasNext() {
        if (next == null && !over) {
            next = step.get();
            over = next == null;
        }
        return next != null;
    }

    @Override
    public T next() {
        if (!hasNext()) {
            throw new NoSuchElementException();
        }
        T own = next;
        next = null;
        return own;
    }
}
