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
using System.Runtime.InteropServices;
using System.Text;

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
    internal static extern int tpdf_value_decode(byte[] data, nuint len, out IntPtr value);

    [DllImport(Library)]
    internal static extern int tpdf_value_show(IntPtr value, out IntPtr text);

    [DllImport(Library)]
    internal static extern void tpdf_value_free(IntPtr value);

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

/// <summary>The values one call hands in, freed when it is over.</summary>
internal sealed class Crossing : IDisposable
{
    private readonly List<IntPtr> _values = new();

    /// <summary>What <paramref name="write"/> writes, as the engine's own value.</summary>
    internal IntPtr Value(Action<BlockWriter> write)
    {
        var writer = new BlockWriter();
        write(writer);
        var block = writer.End();
        Native.Check(Native.tpdf_value_decode(block, (nuint)block.Length, out var value));
        _values.Add(value);
        return value;
    }

    /// <summary>The value a call answered with, freed, as <paramref name="read"/> reads it.</summary>
    internal static T Take<T>(IntPtr value, Func<BlockReader, T> read)
    {
        IntPtr buffer;
        try
        {
            Native.Check(Native.tpdf_value_encode(value, out buffer));
        }
        finally
        {
            Native.tpdf_value_free(value);
        }
        return read(new BlockReader(Buffers.Take(buffer)));
    }

    public void Dispose()
    {
        foreach (var value in _values)
        {
            Native.tpdf_value_free(value);
        }
        _values.Clear();
    }
}

/// <summary>Reads the nodes of a block, each as what its place holds.</summary>
internal sealed class BlockReader
{
    private readonly byte[] _block;
    private int _at;

    internal BlockReader(byte[] block) => _block = block;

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

    internal byte[] End() => _block.ToArray();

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
