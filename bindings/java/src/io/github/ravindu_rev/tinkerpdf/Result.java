package io.github.ravindu_rev.tinkerpdf;

/**
 * What went right or what went wrong, where a value holds either: one of the
 * two is null.
 */
public record Result<T, E>(T ok, E error) {}
