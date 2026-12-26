/*
 * The C ABI's leg of the parity scripts bindings/parity holds
 * (docs/design/bindings-write.md, Parity scripts): what projected.c, which
 * cargo xtask bindings-project writes, is written with, and the program that
 * runs it.
 *
 * Built and run by cargo xtask bindings-parity, as C99 with every warning an
 * error, so that the two headers are held to what a C compiler has to say of
 * them.
 */
#ifndef HARNESS_H
#define HARNESS_H

#include <math.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "tinker_pdf.h"
#include "tinker_pdf_values.h"

typedef struct Script {
  const char *name;
  void (*run)(void);
} Script;

/* Every script by its name, and a null one. */
extern const Script SCRIPTS[];

/* Text and bytes with their length. */
typedef struct Text {
  const char *data;
  size_t len;
} Text;

typedef struct Bytes {
  const uint8_t *data;
  size_t len;
} Bytes;

/* Ends the program where a call is refused, with the engine's own words. */
void check(enum TpdfStatus status);

/* Writes down what a call was refused with, its sentence and its error, and
 * ends the program where it was not. */
void refused(enum TpdfStatus status);

/* Whether a call went right. Where it was refused, that is written down. */
int went(enum TpdfStatus status);

/* Frees a live object when the program ends, unless it is null. */
void later(void *handle, void (*release)(void *));

/* Writes down that a live object of the type `number` stands there, or none
 * for 0. */
void show_object(int number);

/* Holds a value until the program ends, and hands it back. */
const TpdfValue *keep(TpdfValue *value);

/* Writes a value down, a line of its own. */
void show(const TpdfValue *value);

/* Writes down what a function of a script's is called with, a line a value. */
void show_all(const TpdfValue *args);

/* A file of the checkout TINKER_PDF_ROOT names. */
Bytes file(const char *path);

/* Another value of the same data. */
TpdfValue *copy(const TpdfValue *value);

/* What a call handed over, as a value: null is nothing. */
TpdfValue *string(char *text, size_t len);
TpdfValue *buffer(struct TpdfBuffer *bytes);

/* Text as a call takes it: null-terminated, and held to the end. */
const char *c_text(Text text);

/* What an optional holds, which the script says is there. */
const TpdfValue *held(const TpdfValue *value);

/* What a script asks of every harness. */
struct TpdfDocument *given_open(Bytes bytes);
int given_unlock(struct TpdfDocument *doc, Text password);
struct TpdfEditor *given_edit(struct TpdfDocument *doc);
Bytes given_saved(struct TpdfEditor *editor);
struct TpdfBuilder *given_build(void);
struct TpdfBuilder *given_build20(void);
struct TpdfPageBuilder *given_begin(struct TpdfBuilder *builder, double width, double height);
int given_push(struct TpdfBuilder *builder, struct TpdfPageBuilder *page);
Bytes given_finish(struct TpdfBuilder *builder);
struct TpdfTag *given_tag(Bytes kind);
int given_opened(struct TpdfPageBuilder *page, struct TpdfTag *tag);
int given_closed(struct TpdfPageBuilder *page);
struct TpdfTrustAnchors *given_trusting(Bytes certificate);

static inline int is_there(const TpdfValue *value) {
  return tpdf_value_kind(value) != TPDF_VALUE_KIND_NOTHING;
}

static inline Text text_from(const char *data, size_t len) {
  Text text = {data, len};
  return text;
}

static inline Bytes bytes_from(const char *data, size_t len) {
  Bytes bytes = {(const uint8_t *)data, len};
  return bytes;
}

static inline Text text_of(const TpdfValue *value) {
  Text text;
  text.data = tpdf_value_text(value, &text.len);
  return text;
}

static inline Bytes bytes_of(const TpdfValue *value) {
  Bytes bytes;
  bytes.data = tpdf_value_bytes(value, &bytes.len);
  return bytes;
}

static inline TpdfValue *new_text(Text text) {
  return tpdf_value_new_text(text.data, text.len);
}

static inline TpdfValue *new_bytes(Bytes bytes) {
  return tpdf_value_new_bytes(bytes.data, bytes.len);
}

#endif /* HARNESS_H */
