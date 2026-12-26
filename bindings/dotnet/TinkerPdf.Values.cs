// The facade's values over the C ABI: each crosses whole, in one block of
// bytes, and is read out of it into the types of `Projected/` or written into
// one from them.
//
// The block's form is the table of `docs/design/bindings-write.md`, *Values*.
// Nothing here knows a type: `Projected/` says what each is made of, and
// `cargo xtask bindings-project` writes it.

using System;
using System.Buffers.Binary;
using System.Collections.Generic;
using System.IO;
using System.Runtime.ExceptionServices;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

namespace TinkerPdf;

/// <summary>A value of the facade, which <see cref="Value.Show"/> writes as text.</summary>
public interface IValue
{
    internal void Write(BlockWriter writer);
}

/// <summary>What went right or what went wrong, where a value holds either.</summary>
/// <param name="IsOk">Whether it went right.</param>
/// <param name="Ok">What went right, where it did.</param>
/// <param name="Error">What went wrong, where it did not.</param>
public readonly record struct Result<T, E>(bool IsOk, T? Ok, E? Error);

/// <summary>What every value has in common.</summary>
public static class Value
{
    /// <summary>
    /// The value as text, every byte of it specified and the same in every
    /// language: <c>docs/design/bindings-write.md</c>, <i>Parity scripts</i>.
    /// </summary>
    public static string Show(IValue value)
    {
        using var call = new Crossing();
        Native.Check(Native.tpdf_value_show(call.Value(value.Write), out var text));
        return Native.TakeString(text) ?? string.Empty;
    }
}

internal static partial class Native
{
    [DllImport(Library)]
    internal static extern int tpdf_value_encode(IntPtr value, out IntPtr buffer);

    [DllImport(Library)]
    internal static extern int tpdf_value_decode(
        byte[] data, nuint len, IntPtr[] objects, nuint count, out IntPtr value);

    [DllImport(Library)]
    internal static extern int tpdf_last_error_value(out IntPtr value);

    [DllImport(Library)]
    internal static extern int tpdf_value_show(IntPtr value, out IntPtr text);

    [DllImport(Library)]
    internal static extern void tpdf_value_free(IntPtr value);

    /// <summary>The facade's error the last refused call answered with, or
    /// null where what was refused is the host's own mistake.</summary>
    internal static object? LastError()
    {
        if (tpdf_last_error_value(out var value) != 0 || value == IntPtr.Zero)
        {
            return null;
        }
        return Crossing.Take(value, Codec.ReadError);
    }

    /// <summary>Bytes to hand in: an empty array points at one never read,
    /// since the engine takes a null pointer for bytes left out.</summary>
    internal static byte[]? Pinned(byte[]? bytes) => bytes is { Length: 0 } ? new byte[1] : bytes;

    /// <summary>A constant's bytes, copied, as <paramref name="read"/> reads them.</summary>
    internal static T Lent<T>(IntPtr bytes, nuint length, Func<byte[], T> read)
    {
        var copy = new byte[checked((int)length)];
        Marshal.Copy(bytes, copy, 0, copy.Length);
        return read(copy);
    }
}

/// <summary>The handle of a live object, released once: by its owner, or by
/// the finaliser of one nobody released.</summary>
internal sealed class LiveHandle : SafeHandle
{
    private readonly Action<IntPtr> _free;

    internal LiveHandle(IntPtr raw, Action<IntPtr> free)
        : base(IntPtr.Zero, ownsHandle: true)
    {
        _free = free;
        SetHandle(raw);
    }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        _free(handle);
        return true;
    }
}

/// <summary>What one call hands in, until it is over: the values, freed then,
/// and the live objects, which nobody releases meanwhile.</summary>
internal sealed class Crossing : IDisposable
{
    private readonly List<IntPtr> _values = new();
    private readonly List<SafeHandle> _lent = new();
    private readonly List<(GCHandle Handle, HostCall Call)> _hosts = new();

    /// <summary>What <paramref name="write"/> writes, as the engine's own value.</summary>
    internal IntPtr Value(Action<BlockWriter> write)
    {
        var writer = new BlockWriter(this);
        write(writer);
        var block = writer.End();
        // The engine takes every object, whatever comes of the call.
        var objects = writer.Objects();
        Native.Check(Native.tpdf_value_decode(
            block, (nuint)block.Length, objects, (nuint)objects.Length, out var value));
        _values.Add(value);
        return value;
    }

    /// <summary>The same, which the engine takes in place of this call.</summary>
    internal static IntPtr Made(Action<BlockWriter> write)
    {
        using var call = new Crossing();
        var value = call.Value(write);
        call._values.Clear();
        return value;
    }

    /// <summary>The context of a function of the caller's, as the call it is
    /// handed to calls it: <paramref name="run"/> reads what it is called with
    /// and writes what it answers.</summary>
    internal IntPtr Host(Func<BlockReader, Action<BlockWriter>?> run)
    {
        var own = new HostCall(run);
        var handle = GCHandle.Alloc(own);
        _hosts.Add((handle, own));
        return GCHandle.ToIntPtr(handle);
    }

    /// <summary>Throws what a function of the caller's threw, or as
    /// <paramref name="status"/> says the call was refused.</summary>
    internal void Check(int status)
    {
        foreach (var (_, own) in _hosts)
        {
            own.Rethrow();
        }
        Native.Check(status);
    }

    /// <summary>A live object's handle, or none for one left out.</summary>
    internal IntPtr Lend(SafeHandle? handle)
    {
        if (handle is null)
        {
            return IntPtr.Zero;
        }
        var added = false;
        handle.DangerousAddRef(ref added);
        _lent.Add(handle);
        return handle.DangerousGetHandle();
    }

    /// <summary>The value a call answered with, freed, as <paramref name="read"/> reads it.</summary>
    internal static T Take<T>(IntPtr value, Func<BlockReader, T> read)
    {
        try
        {
            Native.Check(Native.tpdf_value_encode(value, out var buffer));
            return read(new BlockReader(Buffers.Take(buffer), value));
        }
        finally
        {
            Native.tpdf_value_free(value);
        }
    }

    public void Dispose()
    {
        foreach (var value in _values)
        {
            Native.tpdf_value_free(value);
        }
        _values.Clear();
        foreach (var handle in _lent)
        {
            handle.DangerousRelease();
        }
        _lent.Clear();
        foreach (var (handle, _) in _hosts)
        {
            handle.Free();
        }
        _hosts.Clear();
    }
}

/// <summary>
/// A function of the caller's as the engine calls one, whose context is a
/// <see cref="GCHandle"/> to it for as long as the call it is handed to runs.
/// </summary>
/// <remarks>
/// No exception crosses into the engine: the first is kept, the function is not
/// called again, and the call throws it when it is over.
/// </remarks>
internal sealed class HostCall
{
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate IntPtr Callback(IntPtr ctx, IntPtr args);

    // Held for the life of the process, as the engine calls through it.
    private static readonly Callback RanOf = Ran;

    internal static readonly IntPtr Pointer = Marshal.GetFunctionPointerForDelegate(RanOf);

    private readonly Func<BlockReader, Action<BlockWriter>?> _run;
    private ExceptionDispatchInfo? _thrown;

    internal HostCall(Func<BlockReader, Action<BlockWriter>?> run) => _run = run;

    internal void Rethrow() => Volatile.Read(ref _thrown)?.Throw();

    private static IntPtr Ran(IntPtr ctx, IntPtr args)
    {
        var own = (HostCall)GCHandle.FromIntPtr(ctx).Target!;
        if (Volatile.Read(ref own._thrown) is not null)
        {
            return IntPtr.Zero;
        }
        try
        {
            Native.Check(Native.tpdf_value_encode(args, out var buffer));
            var write = own._run(new BlockReader(Buffers.Take(buffer), args));
            return write is null ? IntPtr.Zero : Crossing.Made(write);
        }
        catch (Exception thrown)
        {
            Interlocked.CompareExchange(ref own._thrown, ExceptionDispatchInfo.Capture(thrown), null);
            return IntPtr.Zero;
        }
    }
}

/// <summary>
/// A function of the caller's that the engine keeps, and may call from any
/// thread until it lets go of it.
/// </summary>
/// <remarks>
/// No exception crosses into the engine, and nobody is there to be thrown one:
/// a function that throws has answered nothing.
/// </remarks>
internal static class KeptCall
{
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate IntPtr Callback(IntPtr ctx, IntPtr args);

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate void FreeCallback(IntPtr ctx);

    // Held for the life of the process, as the engine calls through them.
    private static readonly Callback RanOf = Ran;
    private static readonly FreeCallback FreeOf = LetGo;

    internal static readonly IntPtr Pointer = Marshal.GetFunctionPointerForDelegate(RanOf);
    internal static readonly IntPtr Free = Marshal.GetFunctionPointerForDelegate(FreeOf);

    /// <summary>The context of <paramref name="own"/>, which <paramref name="run"/>
    /// calls: the engine's with the call it is handed to.</summary>
    internal static IntPtr Context(Delegate own, Func<BlockReader, Action<BlockWriter>?> run)
    {
        ArgumentNullException.ThrowIfNull(own);
        return GCHandle.ToIntPtr(GCHandle.Alloc(run));
    }

    private static IntPtr Ran(IntPtr ctx, IntPtr args)
    {
        try
        {
            var run = (Func<BlockReader, Action<BlockWriter>?>)GCHandle.FromIntPtr(ctx).Target!;
            Native.Check(Native.tpdf_value_encode(args, out var buffer));
            var write = run(new BlockReader(Buffers.Take(buffer), args));
            return write is null ? IntPtr.Zero : Crossing.Made(write);
        }
        catch (Exception)
        {
            return IntPtr.Zero;
        }
    }

    private static void LetGo(IntPtr ctx) => GCHandle.FromIntPtr(ctx).Free();
}

/// <summary>A call that takes the live object at a place out of a value.</summary>
internal delegate int TakeObject(IntPtr value, uint place, out IntPtr handle);

/// <summary>A call that makes a value of a live object, for one that holds it.</summary>
internal delegate int ValueOfObject(IntPtr handle, out IntPtr value);

// The classes written by hand whose objects the projected calls take and hand
// out as well.

public sealed partial class Document
{
    internal SafeHandle Handle => _handle;

    internal static Document Own(IntPtr raw) => new(raw);
}

public sealed partial class Editor
{
    internal SafeHandle Handle => _handle;

    internal static Editor Own(IntPtr raw) => new(raw);
}

public sealed partial class Checkpoint
{
    internal SafeHandle Handle => _handle;

    internal static Checkpoint Own(IntPtr raw) => new(raw);
}

public sealed partial class Tag
{
    private Tag(IntPtr raw) => _handle = new ReadHandle(raw, Native.tpdf_tag_free);

    internal SafeHandle Handle => _handle;

    internal static Tag Own(IntPtr raw) => new(raw);
}

public sealed partial class TrustAnchors
{
    private TrustAnchors(IntPtr raw)
    {
        _handle = new TrustAnchorsHandle();
        Marshal.InitHandle(_handle, raw);
    }

    internal SafeHandle Handle => _handle;

    internal static TrustAnchors Own(IntPtr raw) => new(raw);
}

public sealed partial class Bitmap
{
    internal SafeHandle Handle => _handle;

    internal static Bitmap Own(IntPtr raw) => new(raw);
}

public sealed partial class PageBuilder
{
    internal SafeHandle Handle => _handle;

    internal static PageBuilder Own(IntPtr raw) => new(raw);
}

public sealed partial class DocumentBuilder
{
    internal SafeHandle Handle => _handle;

    internal static DocumentBuilder Own(IntPtr raw) => new(raw);
}

/// <summary>Reads the nodes of a block, each as what its place holds.</summary>
internal sealed class BlockReader
{
    private readonly byte[] _block;
    private readonly IntPtr _value;
    private int _at;

    internal BlockReader(byte[] block, IntPtr value) => (_block, _value) = (block, value);

    /// <summary>The type of the next node, an arm or a record, which is not passed.</summary>
    internal ushort Type()
    {
        var tag = _block[_at];
        return tag is 9 or 10
            ? BinaryPrimitives.ReadUInt16LittleEndian(_block.AsSpan(_at + 1, 2))
            : throw Wrong("a type", tag);
    }

    /// <summary>The live object the next node is, taken out of the value.</summary>
    internal IntPtr Object(TakeObject take)
    {
        Tagged(11, "an object");
        var place = BinaryPrimitives.ReadUInt32LittleEndian(Bytes(4));
        Native.Check(take(_value, place, out var handle));
        return handle;
    }

    private byte Tag() => _block[_at++];

    private InvalidDataException Wrong(string wanted, byte tag) =>
        new($"the engine's value has tag {tag} at byte {_at - 1}, where {wanted} belongs");

    private void Tagged(byte tag, string wanted)
    {
        var found = Tag();
        if (found != tag)
        {
            throw Wrong(wanted, found);
        }
    }

    private ReadOnlySpan<byte> Bytes(int count)
    {
        var bytes = _block.AsSpan(_at, count);
        _at += count;
        return bytes;
    }

    private ushort Short() => BinaryPrimitives.ReadUInt16LittleEndian(Bytes(2));

    private ulong Long() => BinaryPrimitives.ReadUInt64LittleEndian(Bytes(8));

    internal bool Bool()
    {
        var tag = Tag();
        return tag switch { 1 => false, 2 => true, _ => throw Wrong("a boolean", tag) };
    }

    internal long Int()
    {
        Tagged(3, "a signed integer");
        return unchecked((long)Long());
    }

    internal ulong Uint()
    {
        Tagged(4, "an unsigned integer");
        return Long();
    }

    internal double Real()
    {
        Tagged(5, "a number");
        return BitConverter.UInt64BitsToDouble(Long());
    }

    internal Rune Rune() => new(checked((uint)Uint()));

    internal string Text()
    {
        Tagged(6, "text");
        return Encoding.UTF8.GetString(Bytes(checked((int)Long())));
    }

    internal byte[] Data()
    {
        Tagged(7, "bytes");
        return Bytes(checked((int)Long())).ToArray();
    }

    /// <summary>Whether the next node is nothing, which is passed.</summary>
    internal bool Nothing()
    {
        if (_block[_at] != 0)
        {
            return false;
        }
        _at += 1;
        return true;
    }

    internal T? Option<T>(Func<BlockReader, T> read)
        where T : class => Nothing() ? null : read(this);

    internal T? OptionValue<T>(Func<BlockReader, T> read)
        where T : struct => Nothing() ? null : read(this);

    internal IReadOnlyList<T> List<T>(Func<BlockReader, T> read)
    {
        Tagged(8, "a list");
        var all = new T[checked((int)Long())];
        for (var at = 0; at < all.Length; at++)
        {
            all[at] = read(this);
        }
        return all;
    }

    /// <summary>A list of as many parts as <paramref name="read"/> reads.</summary>
    internal T Parts<T>(ulong count, Func<BlockReader, T> read)
    {
        Tagged(8, "a list");
        var found = Long();
        return found == count
            ? read(this)
            : throw new InvalidDataException($"the engine's value has {found} parts, where {count} belong");
    }

    internal Result<T, E> Result<T, E>(Func<BlockReader, T> right, Func<BlockReader, E> wrong)
    {
        var (arm, _) = Arms(0);
        return arm == 0
            ? new Result<T, E>(true, right(this), default)
            : new Result<T, E>(false, default, wrong(this));
    }

    /// <summary>The arm of the enum numbered <paramref name="of"/>.</summary>
    internal int Arm(ushort of)
    {
        Tagged(9, "an arm of an enum");
        OfType(of);
        return Short();
    }

    /// <summary>The arm and the number of fields of a record of the type numbered <paramref name="of"/>.</summary>
    internal (int Arm, int Fields) Arms(ushort of)
    {
        Tagged(10, "a record");
        OfType(of);
        return (Short(), Short());
    }

    /// <summary>The number of fields of a record of the type numbered <paramref name="of"/>.</summary>
    internal int Record(ushort of) => Arms(of).Fields;

    private void OfType(ushort of)
    {
        var found = Short();
        if (found != of)
        {
            throw new InvalidDataException($"the engine's value is of type {found}, where {of} belongs");
        }
    }

    /// <summary>
    /// <paramref name="value"/>, with the <paramref name="more"/> fields after
    /// it passed, which a newer engine's record ends in.
    /// </summary>
    internal T Done<T>(int more, T value)
    {
        for (; more > 0; more--)
        {
            Skip();
        }
        return value;
    }

    internal InvalidDataException Unknown(string type, int arm) =>
        new($"the engine's value is arm {arm} of {type}, which this build does not know");

    private void Skip()
    {
        // How many nodes are still to be passed: a list's and a record's are
        // counted when they are met.
        for (ulong left = 1; left > 0; left--)
        {
            var tag = Tag();
            switch (tag)
            {
                case 0 or 1 or 2:
                    break;
                case 3 or 4 or 5:
                    _at += 8;
                    break;
                case 6 or 7:
                    _at += checked((int)Long());
                    break;
                case 8:
                    left += Long();
                    break;
                case 9 or 11:
                    _at += 4;
                    break;
                case 10:
                    _at += 4;
                    left += Short();
                    break;
                default:
                    throw Wrong("a node", tag);
            }
        }
    }
}

/// <summary>Writes the nodes of a block.</summary>
internal sealed class BlockWriter
{
    private readonly MemoryStream _block = new();
    private readonly List<IntPtr> _objects = new();
    private readonly Crossing _call;

    internal BlockWriter(Crossing call) => _call = call;

    internal byte[] End() => _block.ToArray();

    /// <summary>The objects the block names by their places.</summary>
    internal IntPtr[] Objects() => _objects.ToArray();

    internal void Object(SafeHandle handle, ValueOfObject valueOf)
    {
        Native.Check(valueOf(_call.Lend(handle), out var value));
        _block.WriteByte(11);
        Span<byte> bytes = stackalloc byte[4];
        BinaryPrimitives.WriteUInt32LittleEndian(bytes, (uint)_objects.Count);
        _block.Write(bytes);
        _objects.Add(value);
    }

    private void Short(ushort value)
    {
        Span<byte> bytes = stackalloc byte[2];
        BinaryPrimitives.WriteUInt16LittleEndian(bytes, value);
        _block.Write(bytes);
    }

    private void Long(byte tag, ulong value)
    {
        Span<byte> bytes = stackalloc byte[9];
        bytes[0] = tag;
        BinaryPrimitives.WriteUInt64LittleEndian(bytes[1..], value);
        _block.Write(bytes);
    }

    internal void Nothing() => _block.WriteByte(0);

    internal void Bool(bool value) => _block.WriteByte(value ? (byte)2 : (byte)1);

    internal void Int(long value) => Long(3, unchecked((ulong)value));

    internal void Uint(ulong value) => Long(4, value);

    internal void Real(double value) => Long(5, BitConverter.DoubleToUInt64Bits(value));

    internal void Rune(Rune value) => Uint((ulong)value.Value);

    internal void Text(string value)
    {
        var bytes = Encoding.UTF8.GetBytes(value);
        Long(6, (ulong)bytes.Length);
        _block.Write(bytes);
    }

    internal void Data(byte[] value)
    {
        Long(7, (ulong)value.Length);
        _block.Write(value);
    }

    internal void Option<T>(T? value, Action<BlockWriter, T> write)
        where T : class
    {
        if (value is null)
        {
            Nothing();
        }
        else
        {
            write(this, value);
        }
    }

    internal void OptionValue<T>(T? value, Action<BlockWriter, T> write)
        where T : struct
    {
        if (value is null)
        {
            Nothing();
        }
        else
        {
            write(this, value.Value);
        }
    }

    internal void List<T>(IReadOnlyList<T> all, Action<BlockWriter, T> write)
    {
        Parts((ulong)all.Count);
        foreach (var one in all)
        {
            write(this, one);
        }
    }

    /// <summary>Begins a list of so many parts.</summary>
    internal void Parts(ulong count) => Long(8, count);

    internal void Result<T, E>(Result<T, E> value, Action<BlockWriter, T> right, Action<BlockWriter, E> wrong)
    {
        Record(0, value.IsOk ? (ushort)0 : (ushort)1, 1);
        if (value.IsOk)
        {
            right(this, value.Ok!);
        }
        else
        {
            wrong(this, value.Error!);
        }
    }

    internal void Arm(ushort of, int arm)
    {
        _block.WriteByte(9);
        Short(of);
        // A number no arm has is refused by the engine, which names it.
        Short(arm is >= 0 and <= ushort.MaxValue ? (ushort)arm : ushort.MaxValue);
    }

    /// <summary>Begins a record, whose fields follow.</summary>
    internal void Record(ushort of, ushort arm, ushort fields)
    {
        _block.WriteByte(10);
        Short(of);
        Short(arm);
        Short(fields);
    }
}
