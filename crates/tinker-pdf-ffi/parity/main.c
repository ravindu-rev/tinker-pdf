/* What harness.h declares, and the program itself. */

#include "harness.h"

static FILE *out;

/* What is held to the end: values, live objects, and memory of the program's
 * own. */
static TpdfValue **values;
static size_t value_count;
static struct Later {
  void *handle;
  void (*release)(void *);
} *handles;
static size_t handle_count;
static void **memory;
static size_t memory_count;

static void fail(const char *what, const char *of) {
  fprintf(stderr, "c: %s: %s\n", what, of);
  exit(1);
}

static void *grown(void *list, size_t count, size_t size) {
  void *own = realloc(list, (count + 1) * size);
  if (own == NULL) {
    fail("out of memory", "a list");
  }
  return own;
}

static void *allocated(size_t size) {
  void *own = malloc(size == 0 ? 1 : size);
  if (own == NULL) {
    fail("out of memory", "a file");
  }
  memory = grown(memory, memory_count, sizeof *memory);
  memory[memory_count++] = own;
  return own;
}

static const char *directory(const char *variable) {
  const char *path = getenv(variable);
  if (path == NULL) {
    fail("names no directory", variable);
  }
  return path;
}

static char *joined(const char *from, const char *name, const char *end) {
  size_t size = strlen(from) + strlen(name) + strlen(end) + 2;
  char *path = allocated(size);
  snprintf(path, size, "%s/%s%s", from, name, end);
  return path;
}

void check(enum TpdfStatus status) {
  if (status != TPDF_STATUS_OK) {
    const char *message = tpdf_last_error_message();
    fail("a call is refused", message == NULL ? "without a word" : message);
  }
}

void refused(enum TpdfStatus status) {
  TpdfValue *error = NULL;
  const char *message = tpdf_last_error_message();
  if (status == TPDF_STATUS_OK || message == NULL) {
    fail("a call the script says fails", "does not");
  }
  TpdfValue *both = tpdf_value_new_list();
  tpdf_value_push(both, tpdf_value_new_text(message, strlen(message)));
  check(tpdf_last_error_value(&error));
  if (error == NULL) {
    fail("a call is refused", "without an error of the facade's");
  }
  tpdf_value_push(both, error);
  show(keep(both));
}

int went(enum TpdfStatus status) {
  if (status != TPDF_STATUS_OK) {
    refused(status);
  }
  return status == TPDF_STATUS_OK;
}

void later(void *handle, void (*release)(void *)) {
  if (handle != NULL) {
    handles = grown(handles, handle_count, sizeof *handles);
    handles[handle_count].handle = handle;
    handles[handle_count++].release = release;
  }
}

void show_object(int number) {
  if (number == 0) {
    fputs("none\n", out);
  } else {
    fprintf(out, "object %d\n", number);
  }
}

const TpdfValue *keep(TpdfValue *value) {
  if (value != NULL) {
    values = grown(values, value_count, sizeof *values);
    values[value_count++] = value;
  }
  return value;
}

void show(const TpdfValue *value) {
  char *text = NULL;
  check(tpdf_value_show(value, &text));
  fprintf(out, "%s\n", text);
  tpdf_string_free(text);
}

void show_all(const TpdfValue *args) {
  for (size_t at = 0; at < tpdf_value_count(args); at++) {
    show(tpdf_value_at(args, at));
  }
}

Bytes file(const char *path) {
  const char *whole = joined(directory("TINKER_PDF_ROOT"), path, "");
  FILE *from = fopen(whole, "rb");
  long size = 0;
  Bytes bytes = {NULL, 0};
  if (from == NULL || fseek(from, 0, SEEK_END) != 0 || (size = ftell(from)) < 0) {
    fail("does not open", whole);
  }
  rewind(from);
  bytes.len = (size_t)size;
  uint8_t *data = allocated(bytes.len);
  if (fread(data, 1, bytes.len, from) != bytes.len) {
    fail("does not read", whole);
  }
  fclose(from);
  bytes.data = data;
  return bytes;
}

TpdfValue *copy(const TpdfValue *value) {
  TpdfValue *own = tpdf_value_copy(value);
  if (own == NULL) {
    fail("a value has no copy", "an object of it was taken, or has none");
  }
  return own;
}

TpdfValue *string(char *text, size_t len) {
  if (text == NULL) {
    return tpdf_value_new_nothing();
  }
  TpdfValue *own = tpdf_value_new_text(text, len);
  tpdf_string_free(text);
  return own;
}

TpdfValue *buffer(struct TpdfBuffer *bytes) {
  if (bytes == NULL) {
    return tpdf_value_new_nothing();
  }
  size_t len = 0;
  const uint8_t *data = tpdf_buffer_data(bytes, &len);
  TpdfValue *own = tpdf_value_new_bytes(data, len);
  tpdf_buffer_free(bytes);
  return own;
}

const char *c_text(Text text) {
  char *own = allocated(text.len + 1);
  if (text.len > 0) {
    memcpy(own, text.data, text.len);
  }
  own[text.len] = '\0';
  return own;
}

const TpdfValue *held(const TpdfValue *value) {
  if (!is_there(value)) {
    fail("a script asks for", "what is not there");
  }
  return value;
}

static void free_document(void *of) { tpdf_document_free((struct TpdfDocument *)of); }
static void free_editor(void *of) { tpdf_editor_free((struct TpdfEditor *)of); }
static void free_builder(void *of) { tpdf_builder_free((struct TpdfBuilder *)of); }
static void free_page_builder(void *of) { tpdf_page_builder_free((struct TpdfPageBuilder *)of); }

struct TpdfDocument *given_open(Bytes bytes) {
  struct TpdfDocument *doc = NULL;
  check(tpdf_document_open(bytes.data, bytes.len, &doc));
  later(doc, free_document);
  return doc;
}

int given_unlock(struct TpdfDocument *doc, Text password) {
  return tpdf_document_authenticate(doc, c_text(password), NULL) == TPDF_STATUS_OK;
}

struct TpdfEditor *given_edit(struct TpdfDocument *doc) {
  struct TpdfEditor *editor = NULL;
  check(tpdf_document_editor(doc, &editor));
  later(editor, free_editor);
  return editor;
}

Bytes given_saved(struct TpdfEditor *editor) {
  struct TpdfWriteOptions options;
  struct TpdfBuffer *bytes = NULL;
  check(tpdf_write_options_init(&options));
  check(tpdf_editor_save(editor, &options, &bytes));
  return bytes_of(keep(buffer(bytes)));
}

struct TpdfBuilder *given_build(void) {
  struct TpdfBuilder *builder = NULL;
  check(tpdf_builder_new(&builder));
  later(builder, free_builder);
  return builder;
}

struct TpdfBuilder *given_build20(void) {
  struct TpdfBuilder *builder = NULL;
  check(tpdf_builder_new_with_version(2, 0, &builder));
  later(builder, free_builder);
  return builder;
}

struct TpdfPageBuilder *given_begin(struct TpdfBuilder *builder, double width, double height) {
  struct TpdfPageBuilder *page = NULL;
  check(tpdf_builder_begin_page(builder, width, height, &page));
  later(page, free_page_builder);
  return page;
}

int given_push(struct TpdfBuilder *builder, struct TpdfPageBuilder *page) {
  check(tpdf_builder_push_page(builder, page));
  return 1;
}

Bytes given_finish(struct TpdfBuilder *builder) {
  struct TpdfBuffer *bytes = NULL;
  check(tpdf_builder_finish(builder, &bytes));
  return bytes_of(keep(buffer(bytes)));
}

static void free_tag(void *of) { tpdf_tag_free((struct TpdfTag *)of); }
static void free_trust_anchors(void *of) {
  tpdf_trust_anchors_free((struct TpdfTrustAnchors *)of);
}

struct TpdfTag *given_tag(Bytes kind) {
  struct TpdfTag *tag = NULL;
  check(tpdf_tag_new(kind.data, kind.len, &tag));
  later(tag, free_tag);
  return tag;
}

int given_opened(struct TpdfPageBuilder *page, struct TpdfTag *tag) {
  check(tpdf_page_builder_open_tag(page, tag));
  return 1;
}

int given_closed(struct TpdfPageBuilder *page) {
  check(tpdf_page_builder_close_tag(page));
  return 1;
}

struct TpdfTrustAnchors *given_trusting(Bytes certificate) {
  struct TpdfTrustAnchors *anchors = tpdf_trust_anchors_new();
  later(anchors, free_trust_anchors);
  check(tpdf_trust_anchors_add(anchors, certificate.data, certificate.len));
  return anchors;
}

int main(void) {
  const char *to = directory("TINKER_PDF_PARITY_OUT");
  for (const Script *script = SCRIPTS; script->name != NULL; script++) {
    const char *path = joined(to, script->name, ".txt");
    out = fopen(path, "wb");
    if (out == NULL) {
      fail("does not open", path);
    }
    script->run();
    if (fclose(out) != 0) {
      fail("does not close", path);
    }
    printf("SHOWN %s\n", script->name);
  }
  while (value_count > 0) {
    tpdf_value_free(values[--value_count]);
  }
  while (handle_count > 0) {
    struct Later last = handles[--handle_count];
    last.release(last.handle);
  }
  free(handles);
  while (memory_count > 0) {
    free(memory[--memory_count]);
  }
  free(values);
  free(memory);
  return 0;
}
