// What a parity script of bindings/parity has written down, and the text form
// its values are written in (docs/design/bindings-write.md, "Parity scripts").
//
// Projected.cs, which cargo xtask bindings-project writes, has the scripts. A
// record is the engine's own to write; everything else is written here from
// what the package handed back, so a value the package reads wrongly is
// written wrongly.

using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using TinkerPdf;

internal sealed class Shown
{
    private readonly StringBuilder _text = new();

    /// <summary>Runs every script, each into a file of its name.</summary>
    internal static void RunAll(string to)
    {
        foreach (var (name, run) in Projected.Scripts)
        {
            var shown = new Shown();
            run(shown);
            System.IO.File.WriteAllText(Path.Combine(to, name + ".txt"), shown._text.ToString());
            Console.WriteLine($"SHOWN {name}");
        }
    }

    internal void Line(string text) => _text.Append(text).Append('\n');

    /// <summary>A call that is refused: its sentence and its error.</summary>
    internal void Fails(Action run, Func<object, string> text)
    {
        try
        {
            run();
        }
        catch (PdfException refused) when (refused.Error is not null)
        {
            Line(Parts(Text(refused.Message), text(refused.Error)));
            return;
        }
        throw new InvalidOperationException("a call the script says fails does not");
    }

    /// <summary>A call that may be refused: what it answers, or that.</summary>
    internal void Tries(Func<string> run, Func<object, string> text)
    {
        try
        {
            Line(run());
        }
        catch (PdfException refused) when (refused.Error is not null)
        {
            Line(Parts(Text(refused.Message), text(refused.Error)));
        }
    }

    // What a script asks of every harness.

    internal static Document GivenOpen(byte[] bytes) => Document.Open(bytes);

    internal static bool GivenUnlock(Document doc, string password)
    {
        try
        {
            doc.Authenticate(password);
            return true;
        }
        catch (PdfException)
        {
            return false;
        }
    }

    internal static Editor GivenEdit(Document doc) => doc.CreateEditor();

    internal static byte[] GivenSaved(Editor editor) => editor.Save(new WriteOptions());

    internal static DocumentBuilder GivenBuild() => new();

    internal static DocumentBuilder GivenBuild20() => DocumentBuilder.WithVersion(2, 0);

    internal static PageBuilder GivenBegin(DocumentBuilder builder, double width, double height) =>
        builder.BeginPage(width, height);

    internal static void GivenPush(DocumentBuilder builder, PageBuilder page) => builder.PushPage(page);

    internal static byte[] GivenFinish(DocumentBuilder builder) => builder.Finish();

    internal static Tag GivenTag(byte[] kind) => new(kind);

    internal static void GivenOpened(PageBuilder page, Tag tag) => page.OpenTag(tag);

    internal static void GivenClosed(PageBuilder page) => page.CloseTag();

    internal static TrustAnchors GivenTrusting(byte[] certificate)
    {
        var anchors = new TrustAnchors();
        anchors.Add(certificate);
        return anchors;
    }

    /// <summary>A file of the checkout.</summary>
    internal static byte[] File(string path)
    {
        var root = Environment.GetEnvironmentVariable("TINKER_PDF_ROOT")
            ?? throw new InvalidOperationException("TINKER_PDF_ROOT names no directory");
        return System.IO.File.ReadAllBytes(Path.Combine(root, path));
    }

    internal static string Bool(bool one) => one ? "true" : "false";

    internal static string Int(long one) => one.ToString(CultureInfo.InvariantCulture);

    internal static string Uint(ulong one) => one.ToString(CultureInfo.InvariantCulture);

    internal static string Real(double one) => double.IsNaN(one)
        ? "nan"
        : "r" + BitConverter.DoubleToUInt64Bits(one).ToString("x16", CultureInfo.InvariantCulture);

    internal static string Text(string one)
    {
        var text = new StringBuilder("\"");
        foreach (var letter in Encoding.UTF8.GetBytes(one))
        {
            if (letter is >= 0x20 and <= 0x7E && letter != (byte)'"' && letter != (byte)'\\')
            {
                text.Append((char)letter);
            }
            else
            {
                text.Append("\\x").Append(letter.ToString("x2", CultureInfo.InvariantCulture));
            }
        }
        return text.Append('"').ToString();
    }

    internal static string Bytes(byte[] one)
    {
        var hash = 0xcbf29ce484222325UL;
        foreach (var letter in one)
        {
            hash = unchecked((hash ^ letter) * 0x100000001b3UL);
        }
        return $"<{one.Length}:{hash.ToString("x16", CultureInfo.InvariantCulture)}>";
    }

    internal static string Option<T>(T? one, Func<T, string> text)
        where T : class => one is null ? "none" : text(one);

    internal static string OptionValue<T>(T? one, Func<T, string> text)
        where T : struct => one is null ? "none" : text(one.Value);

    internal static string List<T>(IEnumerable<T> all, Func<T, string> text) =>
        Parts(all.Select(text).ToArray());

    internal static string Parts(params string[] all) => "[" + string.Join(", ", all) + "]";

    internal static string Arm(int type, int arm) => $"{type}.{arm}";

    internal static string Object(int type) => $"object {type}";

    internal static string Result<T, E>(Result<T, E> one, Func<T, string> right, Func<E, string> wrong) =>
        one.IsOk ? $"0.0{{{right(one.Ok!)}}}" : $"0.1{{{wrong(one.Error!)}}}";
}
