/* What harness.h declares, and the program itself. */

#include "harness.h"

static FILE *out;

/* What is held to the end: values, and memory of the program's own. */
static TpdfValue **values;
static size_t value_count;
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
  struct TpdfBuffer *block = NULL;
  size_t len = 0;
  TpdfValue *own = NULL;
  check(tpdf_value_encode(value, &block));
  const uint8_t *data = tpdf_buffer_data(block, &len);
  check(tpdf_value_decode(data, len, &own));
  tpdf_buffer_free(block);
  return own;
}

TpdfValue *string(char *text) {
  if (text == NULL) {
    return tpdf_value_new_nothing();
  }
  TpdfValue *own = tpdf_value_new_text(text, strlen(text));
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
  while (memory_count > 0) {
    free(memory[--memory_count]);
  }
  free(values);
  free(memory);
  return 0;
}
