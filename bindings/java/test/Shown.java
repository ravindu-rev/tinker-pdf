import io.github.ravindu_rev.tinkerpdf.Result;
import java.io.IOException;
import java.io.UncheckedIOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.function.Function;

/**
 * What a parity script of {@code bindings/parity} has written down, a line a
 * value, in the text form {@code docs/design/bindings-write.md} gives
 * (<i>Parity scripts</i>).
 *
 * <p>{@code Projected.java}, which {@code cargo xtask bindings-project}
 * writes, has the scripts. A record is the engine's own to write; everything
 * else is written here from what the package handed back, so a value the
 * package reads wrongly is written wrongly.
 */
final class Shown {
    private final StringBuilder text = new StringBuilder();

    /** Runs every script, each into a file of its name in {@code to}. */
    static void runAll(Path to) {
        Projected.run((name, run) -> {
            Shown shown = new Shown();
            run.accept(shown);
            try {
                Files.writeString(to.resolve(name + ".txt"), shown.text.toString());
            } catch (IOException e) {
                throw new UncheckedIOException(e);
            }
            System.out.println("SHOWN " + name);
        });
    }

    void line(String text) {
        this.text.append(text).append('\n');
    }

    /** A file of the checkout. */
    static byte[] file(String path) {
        try {
            return Files.readAllBytes(Path.of(System.getenv("TINKER_PDF_ROOT"), path));
        } catch (IOException e) {
            throw new UncheckedIOException(e);
        }
    }

    /** What is there, once, and nothing where it is not. */
    static <T> List<T> there(T one) {
        return one == null ? List.of() : List.of(one);
    }

    static String bool(boolean one) {
        return Boolean.toString(one);
    }

    static String signed(long one) {
        return Long.toString(one);
    }

    static String unsigned(long one) {
        return Long.toUnsignedString(one);
    }

    static String real(double one) {
        return Double.isNaN(one) ? "nan" : String.format("r%016x", Double.doubleToRawLongBits(one));
    }

    static String text(String one) {
        StringBuilder text = new StringBuilder("\"");
        for (byte letter : one.getBytes(StandardCharsets.UTF_8)) {
            if (letter >= 0x20 && letter <= 0x7E && letter != '"' && letter != '\\') {
                text.append((char) letter);
            } else {
                text.append(String.format("\\x%02x", letter));
            }
        }
        return text.append('"').toString();
    }

    static String bytes(byte[] one) {
        long hash = 0xcbf29ce484222325L;
        for (byte letter : one) {
            hash = (hash ^ Byte.toUnsignedLong(letter)) * 0x100000001b3L;
        }
        return String.format("<%d:%016x>", one.length, hash);
    }

    static <T> String option(T one, Function<T, String> text) {
        return one == null ? "none" : text.apply(one);
    }

    static <T> String list(List<T> all, Function<T, String> text) {
        return parts(all.stream().map(text).toArray(String[]::new));
    }

    static String parts(String... all) {
        return "[" + String.join(", ", all) + "]";
    }

    static String arm(int type, Enum<?> arm) {
        return type + "." + arm.ordinal();
    }

    static String object(int type) {
        return "object " + type;
    }

    static <T, E> String result(Result<T, E> one, Function<T, String> right, Function<E, String> wrong) {
        return one.error() == null
                ? "0.0{" + option(one.ok(), right) + "}"
                : "0.1{" + wrong.apply(one.error()) + "}";
    }
}
