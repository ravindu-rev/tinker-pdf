# frozen_string_literal: true

module TinkerPdf
  # The facade's values over the C ABI: each crosses whole, in one block of
  # bytes, and is read out of it into the types of projected/ or written into
  # one from them.
  #
  # The block's form is the table of docs/design/bindings-write.md, Values.
  # What a type is made of is said in letters, those of the same document:
  # b a boolean, i and u and their bits an integer, z a size, r a double, c a
  # character, t text, y bytes, ? what follows or nil, [ an array of what
  # follows, ( and ) an array of the parts between them, = a Result of the two
  # that follow, and #7; the type numbered 7. projected/ says them, and
  # `cargo xtask bindings-project` writes it.
  module Values
    # A type: its number, and its fields' names and letters by arm. The arm of
    # a struct is 0, and an enum that carries nothing has none.
    Type = Struct.new(:number, :name, :arms, :classes)

    TYPES = {} # rubocop:disable Style/MutableConstant

    # A type that is a live object: the class that holds one, and the calls
    # that take one out of a value and make a value of one.
    Kind = Struct.new(:klass, :take, :value)

    OBJECTS = {} # rubocop:disable Style/MutableConstant

    # What every value has in common.
    module Value
      # The value as text, every byte of it specified and the same in every
      # language: docs/design/bindings-write.md, Parity scripts.
      def show
        Values.show(self, "##{self.class::TYPE};")
      end
    end

    module_function

    # A struct of these fields, of the type numbered +number+.
    def struct(number, name, **fields)
      made = record(number, 0, fields)
      TYPES[number] = Type.new(number, name, { 0 => fields }, { 0 => made })
      made
    end

    # A module with a struct an arm in it, whose fields +arms+ has by the
    # arm's number and name.
    def arms(number, name, **arms)
      made = Module.new
      type = TYPES[number] = Type.new(number, name, {}, {})
      arms.each do |arm, (arm_number, fields)|
        type.arms[arm_number] = fields
        made.const_set(arm, type.classes[arm_number] = record(number, arm_number, fields).include(made))
      end
      made
    end

    # A class that holds a live object of the type numbered +number+, which the
    # call +free+ releases.
    def object(number, free:, take: nil, value: nil)
      made = Class.new(Live)
      made.const_set(:FREE, free)
      OBJECTS[number] = Kind.new(made, take, value)
      made
    end

    # The same of a class written by hand, which has its pointer as every one
    # of them does.
    def carried(number, klass, take: nil, value: nil)
      OBJECTS[number] = Kind.new(klass, take, value)
    end

    # An object that holds the engine's own at +pointer+.
    def own(number, pointer)
      klass = OBJECTS.fetch(number).klass
      made = klass.allocate
      made.instance_variable_set(:@pointer, pointer)
      made.send(:hold) if made.is_a?(Live)
      made
    end

    # The engine's own of a live object of the type numbered +number+.
    def pointer(object, number, name)
      klass = OBJECTS.fetch(number).klass
      raise ArgumentError, "#{name} is a #{object.class}, where a #{klass} belongs" unless object.is_a?(klass)

      object.instance_variable_get(:@pointer) or raise ArgumentError, "#{name} is closed"
    end

    # A module of constants, an arm each.
    def constants(**arms)
      made = Module.new
      arms.each { |arm, number| made.const_set(arm, number) }
      made
    end

    def record(number, arm, fields)
      made = if fields.empty?
               Class.new do
                 def ==(other) = other.instance_of?(self.class)
                 alias_method :eql?, :==
                 def hash = self.class.hash
                 def to_a = []
               end
             else
               Struct.new(*fields.keys, keyword_init: true)
             end
      made.include(Value)
      made.const_set(:TYPE, number)
      made.const_set(:ARM, arm)
      made
    end

    # The letters of one kind at +at+: what it is, what it says beside that,
    # and where the next begins.
    def kind(letters, at)
      letter = letters[at]
      case letter
      when 'i', 'u'
        bits = letters[(at + 1)..][/\A\d+/]
        [letter, bits.to_i, at + 1 + bits.length]
      when '#'
        stop = letters.index(';', at)
        [letter, letters[(at + 1)...stop].to_i, stop + 1]
      when '?', '['
        [letter, at + 1, after(letters, at + 1)]
      when '='
        wrong = after(letters, at + 1)
        [letter, [at + 1, wrong], after(letters, wrong)]
      when '('
        parts = []
        place = at + 1
        until letters[place] == ')'
          parts << place
          place = after(letters, place)
        end
        [letter, parts, place + 1]
      else
        [letter, nil, at + 1]
      end
    end

    def after(letters, at) = kind(letters, at).last

    def show(value, letters)
      Crossing.open do |call|
        text = Raw.slot
        Raw.check(Native.tpdf_value_show(call.value(value, letters), text))
        Raw.take_string(text)
      end
    end

    # A constant's bytes, which the engine lends for ever, copied.
    def lent
      length = Raw.slot
      yield(length)[0, Raw.u64(length)]
    end

    # A value the engine hands over, freed, as +letters+ say it is.
    def take(value, letters)
      with(value) { |reader| reader.read(letters, 0) }
    end

    # The facade's error the last refused call on this thread answered with,
    # nil where what was refused is the host's own mistake.
    def last_error
      out = Raw.slot
      return nil unless Native.tpdf_last_error_value(out).zero? && !out.ptr.null?

      with(out.ptr) { |reader| reader.read("##{reader.type_number};", 0) }
    end

    def with(value)
      buffer = Raw.slot
      Raw.check(Native.tpdf_value_encode(value, buffer))
      yield(Reader.new(Raw.take_buffer(buffer.ptr), value))
    ensure
      Native.tpdf_value_free(value)
    end
  end

  # A live object of the facade: the engine's own, which #close releases, or
  # the garbage collector where nobody did.
  class Live
    class << self
      private :new

      # What releases the engine's own, which must not hold the object it is of.
      def release(address, free)
        proc { Native.public_send(free, Fiddle::Pointer.new(address)) }
      end
    end

    # Releases it. A second call does nothing.
    def close
      return if @pointer.nil?

      ::ObjectSpace.undefine_finalizer(self)
      Native.public_send(self.class::FREE, @pointer)
      @pointer = nil
    end

    private

    def hold
      ::ObjectSpace.define_finalizer(self, Live.release(@pointer.to_i, self.class::FREE))
    end
  end

  # What one call hands in, freed when it is over.
  class Crossing
    def self.open
      call = new
      yield(call)
    ensure
      call.close
    end

    # +value+ as the engine's own, which the engine takes in place of a call.
    def self.made(value, letters, name)
      call = new
      out = call.value(value, letters, name)
      call.leave
      out
    end

    def initialize
      @values = []
      @kept = []
      @hosts = []
    end

    def close
      @values.each { |value| Native.tpdf_value_free(value) }
      @values.clear
      @hosts.each(&:close)
      @hosts.clear
    end

    # Leaves its values to whoever has them now.
    def leave = @values.clear

    # The context of a function of the caller's, as the call it is handed to
    # calls it: +args+ and +answer+ say in letters what it is called with and
    # what it answers.
    def host(own, args, answer, name)
      raise ArgumentError, "#{name}: a function belongs here, not a #{own.class}" unless own.respond_to?(:call)

      @hosts << HostCall.new(own, args, answer, name)
      @hosts.last.number
    end

    # Raises what a function of the caller's raised, or as +status+ says the
    # call was refused.
    def check(status)
      @hosts.each(&:raise_own)
      Raw.check(status)
    end

    # +value+ as the engine's own, which +letters+ say it is.
    def value(value, letters, name = 'the value')
      writer = Writer.new.write(value, letters, 0, name)
      block = writer.block
      objects = writer.objects.pack('J*')
      out = Raw.slot
      # The engine takes every object, whatever comes of the call.
      Raw.check(Native.tpdf_value_decode(block, block.bytesize, objects, writer.objects.length, out))
      @values << out.ptr
      out.ptr
    end

    # One that may be left out: a null pointer for nil.
    def optional(value, letters, name) = value.nil? ? nil : value(value, letters, name)

    # The engine's own of a live object, which is kept until the call is over;
    # a null pointer for nil, which a call that needs one refuses.
    def lend(object, number, name)
      return nil if object.nil?

      @kept << object
      Values.pointer(object, number, name)
    end

    # Text for C, where a null byte ends one, so a text that holds one is
    # refused.
    def text(value, name)
      return nil if value.nil?
      raise ArgumentError, "#{name} is no String" unless value.is_a?(String)
      raise ArgumentError, "#{name} holds a null character" if value.include?("\0")

      Raw.cstr(value)
    end

    # Bytes for C, which refuses a null pointer even for none.
    def bytes(value, name)
      return nil if value.nil?
      raise ArgumentError, "#{name} is no String" unless value.is_a?(String)

      value.empty? ? "\0".b : value
    end

    # An integer for C, which would take the low bits of one too large.
    def integer(value, letters, name)
      letter, bits, = Values.kind(letters, 0)
      bits ||= 64
      range = letter == 'i' ? (-(2**(bits - 1))...(2**(bits - 1))) : (0...(2**bits))
      return value if value.is_a?(Integer) && range.cover?(value)

      raise ArgumentError, "#{name} is #{value.inspect}, which is no integer from #{range.first} to #{range.last - 1}"
    end

    # Runs a call that writes its answer to the pointers it is handed, and
    # reads that as +letters+ say it is.
    def answer(letters)
      if letters == 'n'
        check(yield)
        return nil
      end
      letter, inner, = Values.kind(letters, 0)
      optional = letter == '?'
      own = optional ? inner : 0
      letter, bits, = Values.kind(letters, own)
      out = Raw.slot
      whole = letter == '#' && (Values::TYPES.key?(bits) || Values::OBJECTS.key?(bits))
      has = Raw.slot if optional && 'biuzrc#'.include?(letter) && !whole
      length = Raw.slot if letter == 't'
      check(has ? yield(has, out) : yield(*[out, length].compact))
      return nil if has && Raw.i32(has).zero?

      case letter
      when 'b' then Raw.i32(out) != 0
      when 'i' then out[0, bits / 8].unpack1({ 8 => 'c', 16 => 's', 32 => 'l', 64 => 'q' }.fetch(bits))
      when 'u' then out[0, bits / 8].unpack1({ 8 => 'C', 16 => 'S', 32 => 'L', 64 => 'Q' }.fetch(bits))
      when 'z' then Raw.u64(out)
      when 'r' then Raw.f64(out)
      when 'c' then [Raw.u32(out)].pack('U')
      when 't' then Raw.take_text(out, length)
      when 'y' then Raw.take_buffer(out.ptr)
      when '#'
        if whole && optional && out.ptr.null?
          nil
        elsif Values::OBJECTS.key?(bits)
          Values.own(bits, out.ptr)
        elsif whole
          Values.take(out.ptr, letters[own..])
        else
          Raw.i32(out)
        end
      else
        optional && out.ptr.null? ? nil : Values.take(out.ptr, letters[own..])
      end
    end
  end

  # A function of the caller's as the engine calls one, whose context is the
  # number it is kept under for as long as the call it is handed to runs.
  #
  # Nothing raised crosses into the engine: it is kept, the function is not
  # called again, and the call raises it when it is over.
  class HostCall
    @kept = {}
    @next = 0

    class << self
      def keep(own)
        @next += 1
        @kept[@next] = own
        @next
      end

      def leave(number) = @kept.delete(number)

      def ran(number, args) = @kept[number]&.ran(args) || 0
    end

    # One for every function, as long as the process lives.
    FUNCTION = Fiddle::Closure::BlockCaller.new(
      Fiddle::TYPE_VOIDP, [Fiddle::TYPE_VOIDP, Fiddle::TYPE_VOIDP]
    ) { |context, args| HostCall.ran(context.to_i, args) }

    attr_reader :number

    def initialize(own, args, answer, name)
      @own = own
      @args = args
      @answer = answer
      @name = name
      @raised = nil
      @number = HostCall.keep(self)
    end

    def close = HostCall.leave(@number)

    def raise_own
      raise @raised unless @raised.nil?
    end

    def ran(args)
      return 0 unless @raised.nil?

      HostCall.asked(@own, args, @args, @answer, @name)
    rescue Exception => e # rubocop:disable Lint/RescueException
      @raised = e
      0
    end

    # What `own` answers when it is called with the engine's own `args`, as one
    # of the engine's own.
    def self.asked(own, args, letters, answer, name)
      out = Raw.slot
      Raw.check(Native.tpdf_value_encode(args, out))
      answered = own.call(*Reader.new(Raw.take_buffer(out.ptr), args).read(letters, 0))
      # What a function answers that nothing is asked of is left.
      answer == 'n' ? 0 : Crossing.made(answered, answer, name).to_i
    end
  end

  # A function of the caller's that the engine keeps until it lets go of it.
  #
  # The engine lets go of one wherever the last that holds it goes, on a thread
  # of its own for all Ruby knows, so nothing of Ruby's is called for it: a mark
  # is set beside the number the function is kept under, and the next one kept
  # clears away what is marked. What a function raises has nobody to be raised
  # to: it is warned of, and the function has answered nothing.
  module KeptCall
    # The mark, an i32, and the number, a u64.
    SIZE = 16
    FREE = Native['tpdf_host_let_go']

    @kept = {}
    @next = 0

    class << self
      # The context of `own`, which `letters` say what it is called with and
      # answers.
      def keep(own, letters, answer, name)
        raise ArgumentError, "#{name} is no function" unless own.respond_to?(:call)

        clear
        @next += 1
        context = Fiddle::Pointer.malloc(SIZE)
        context[0, SIZE] = [0, @next].pack('l<x4Q<')
        @kept[@next] = [context, own, letters, answer, name]
        context
      end

      # How many the engine has not let go of yet.
      def count
        clear
        @kept.length
      end

      def ran(context, args)
        number = context[8, 8].unpack1('Q<')
        _, own, letters, answer, name = @kept.fetch(number)
        HostCall.asked(own, args, letters, answer, name)
      rescue Exception => e # rubocop:disable Lint/RescueException
        warn("#{name || 'a function'} raised #{e.class}: #{e.message}")
        0
      end

      private

      def clear
        @kept.delete_if do |_, (context, *)|
          is_marked = !context[0, 4].unpack1('l<').zero?
          Fiddle.free(context.to_i) if is_marked
          is_marked
        end
      end
    end

    # One for every function, as long as the process lives.
    FUNCTION = Fiddle::Closure::BlockCaller.new(
      Fiddle::TYPE_VOIDP, [Fiddle::TYPE_VOIDP, Fiddle::TYPE_VOIDP]
    ) { |context, args| KeptCall.ran(context, args) }
  end

  # Reads the nodes of a block, each as what its place holds.
  class Reader
    def initialize(block, value = nil)
      @block = block
      @value = value
      @at = 0
    end

    # The number of the type of the next node, an arm or a record.
    def type_number = @block.byteslice(@at + 1, 2).unpack1('S<')

    def read(letters, at)
      letter, inner, = Values.kind(letters, at)
      return optional(letters, inner) if letter == '?'

      tag = byte
      case letter
      when 'n' then tag.zero? ? nil : wrong(tag, 'nothing')
      when 'b' then [1, 2].include?(tag) ? tag == 2 : wrong(tag, 'a boolean')
      when 'i' then number(tag, 3, 'q<', 'a signed integer')
      when 'u', 'z' then number(tag, 4, 'Q<', 'an unsigned integer')
      when 'r' then number(tag, 5, 'E', 'a number')
      when 'c' then [number(tag, 4, 'Q<', 'a character')].pack('U')
      when 't' then run(tag, 6, 'text').force_encoding(Encoding::UTF_8)
      when 'y' then run(tag, 7, 'bytes')
      when '[' then Array.new(number(tag, 8, 'Q<', 'a list')) { read(letters, inner) }
      when '('
        count = number(tag, 8, 'Q<', 'a list')
        wrong(tag, "#{inner.length} parts") unless count == inner.length
        inner.map { |part| read(letters, part) }
      when '=' then result(tag, letters, inner)
      when '#' then type(tag, inner)
      end
    end

    private

    def take(count)
      bytes = @block.byteslice(@at, count)
      raise TypeError, "the engine's value ends at byte #{@block.bytesize}, inside a node" unless bytes&.bytesize == count

      @at += count
      bytes
    end

    def byte = take(1).ord

    def wrong(tag, wanted)
      raise TypeError, "the engine's value has tag #{tag} at byte #{@at - 1}, where #{wanted} belongs"
    end

    def number(tag, own, packed, wanted)
      wrong(tag, wanted) unless tag == own
      take(8).unpack1(packed)
    end

    def run(tag, own, wanted) = take(number(tag, own, 'Q<', wanted))

    def optional(letters, inner)
      if @block.getbyte(@at).zero?
        @at += 1
        nil
      else
        read(letters, inner)
      end
    end

    def record(tag, own)
      wrong(tag, 'a record') unless tag == 10
      number, arm, count = take(6).unpack('S<3')
      raise TypeError, "the engine's value is of type #{number}, where #{own} belongs" unless number == own

      [arm, count]
    end

    def result(tag, letters, (right, wrong))
      arm, = record(tag, 0)
      arm.zero? ? Result.new(ok: read(letters, right)) : Result.new(error: read(letters, wrong))
    end

    def object(tag, own)
      wrong(tag, 'an object') unless tag == 11
      out = Raw.slot
      Raw.check(Native.public_send(Values::OBJECTS[own].take, @value, take(4).unpack1('L<'), out))
      Values.own(own, out.ptr)
    end

    def type(tag, own)
      return object(tag, own) if Values::OBJECTS.key?(own)

      type = Values::TYPES[own]
      unless type
        wrong(tag, 'an arm of an enum') unless tag == 9
        number, arm = take(4).unpack('S<2')
        raise TypeError, "the engine's value is of type #{number}, where #{own} belongs" unless number == own

        return arm
      end
      arm, count = record(tag, own)
      fields = type.arms[arm]
      raise TypeError, "the engine's value is arm #{arm} of #{type.name}, which this build does not know" unless fields

      known = fields.transform_values { |letters| read(letters, 0) }
      # A newer engine's record ends in fields this build does not know.
      (count - fields.length).times { skip }
      known.empty? ? type.classes[arm].new : type.classes[arm].new(**known)
    end

    def skip
      # A list's and a record's nodes are counted when they are met.
      left = 1
      while left.positive?
        case tag = byte
        when 0..2 then nil
        when 3..5 then take(8)
        when 6, 7 then take(take(8).unpack1('Q<'))
        when 8 then left += take(8).unpack1('Q<')
        when 9, 11 then take(4)
        when 10 then left += take(6).unpack('S<3').last
        else wrong(tag, 'a node')
        end
        left -= 1
      end
    end
  end

  # Writes the nodes of a block. A value of another shape than the letters say
  # is refused with its place.
  class Writer
    # The block, and the addresses of the objects it names by their places.
    attr_reader :block, :objects

    def initialize
      @block = String.new(encoding: Encoding::BINARY)
      @objects = []
    end

    def write(value, letters, at, name)
      letter, inner, = Values.kind(letters, at)
      case letter
      when '?' then value.nil? ? node(0) : write(value, letters, inner, name)
      when 'n' then node(0)
      when 'b' then [true, false].include?(value) ? node(value ? 2 : 1) : refuse(value, name, 'a boolean')
      when 'i', 'u', 'z' then integer(value, name)
      when 'r' then value.is_a?(Numeric) ? node(5, [value.to_f].pack('E')) : refuse(value, name, 'a number')
      when 'c'
        refuse(value, name, 'a character') unless value.is_a?(String) && value.length == 1
        integer(value.ord, name)
      when 't' then run(6, value.is_a?(String) ? value.encode(Encoding::UTF_8) : refuse(value, name, 'text'))
      when 'y' then run(7, value.is_a?(String) ? value : refuse(value, name, 'bytes'))
      when '[' then list(value, name) { |one, place| write(one, letters, inner, place) }
      when '('
        refuse(value, name, "#{inner.length} parts") unless value.is_a?(Array) && value.length == inner.length
        parts = inner.each
        list(value, name) { |one, place| write(one, letters, parts.next, place) }
      when '=' then result(value, letters, inner, name)
      when '#' then type(value, inner, name)
      end
      self
    end

    private

    def refuse(value, name, wanted)
      raise ArgumentError, "#{name} is #{value.nil? ? 'nil' : "a #{value.class}"}, where #{wanted} belongs"
    end

    def node(tag, bytes = '')
      @block << tag.chr << bytes
    end

    def run(tag, value)
      node(tag, [value.bytesize].pack('Q<'))
      @block << value.b
    end

    # The engine holds an integer to the range of its place; one no 64 bits
    # hold is refused here.
    def integer(value, name)
      refuse(value, name, 'an integer') unless value.is_a?(Integer)
      if value.negative?
        refuse(value, name, 'an integer of 64 bits') if value < -(2**63)
        node(3, [value].pack('q<'))
      else
        refuse(value, name, 'an integer of 64 bits') if value >= 2**64
        node(4, [value].pack('Q<'))
      end
    end

    def list(value, name)
      refuse(value, name, 'an Array') unless value.is_a?(Array)
      node(8, [value.length].pack('Q<'))
      value.each_with_index { |one, at| yield(one, "#{name}[#{at}]") }
    end

    def result(value, letters, (right, wrong), name)
      refuse(value, name, 'a Result') unless value.is_a?(Result)
      node(10, [0, value.error.nil? ? 0 : 1, 1].pack('S<3'))
      if value.error.nil?
        write(value.ok, letters, right, "#{name}.ok")
      else
        write(value.error, letters, wrong, "#{name}.error")
      end
    end

    def object(value, own, name)
      out = Raw.slot
      Raw.check(Native.public_send(Values::OBJECTS[own].value, Values.pointer(value, own, name), out))
      node(11, [@objects.length].pack('L<'))
      @objects << out.ptr.to_i
    end

    def type(value, own, name)
      return object(value, own, name) if Values::OBJECTS.key?(own)

      type = Values::TYPES[own]
      unless type
        refuse(value, name, 'an arm of an enum') unless value.is_a?(Integer)
        # A number no arm has is refused by the engine, which names it.
        return node(9, [own, value.between?(0, 0xFFFF) ? value : 0xFFFF].pack('S<2'))
      end
      refuse(value, name, "a #{type.name}") unless type.classes.value?(value.class)
      arm = value.class::ARM
      fields = type.arms[arm]
      node(10, [own, arm, fields.length].pack('S<3'))
      fields.each { |field, letters| write(value.public_send(field), letters, 0, "#{name}.#{field}") }
    end
  end

  # What went right or what went wrong, where a value holds either: one of the
  # two is nil.
  Result = Struct.new(:ok, :error, keyword_init: true)

  module Native
    extern 'int tpdf_value_encode(const void *value, void **out)'
    extern 'int tpdf_value_decode(const uint8_t *data, size_t len, void *objects, size_t count, void **out)'
    extern 'int tpdf_last_error_value(void **out)'
    extern 'int tpdf_value_show(const void *value, char **out)'
    extern 'void tpdf_value_free(void *value)'
  end
end
