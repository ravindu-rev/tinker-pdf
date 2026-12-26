# frozen_string_literal: true

require_relative 'projected'

# What a parity script of bindings/parity has written down, a line a value
# (docs/design/bindings-write.md, Parity scripts). projected.rb, which
# `cargo xtask bindings-project` writes, has the scripts.
class Shown
  attr_reader :text

  # Runs every script, each into a file of its name in the directory +to+.
  def self.run_all(to)
    Projected::SCRIPTS.each do |name, script|
      shown = new
      Projected.public_send(script, shown)
      File.binwrite(File.join(to, "#{name}.txt"), shown.text)
      puts "SHOWN #{name}"
    end
  end

  # A file of the checkout.
  def self.file(path) = File.binread(File.join(ENV.fetch('TINKER_PDF_ROOT'), path))

  # What a script asks of every harness.
  class << self
    def given_open(bytes) = TinkerPdf::Document.open(bytes)

    def given_unlock(doc, password)
      doc.authenticate(password)
      true
    rescue TinkerPdf::Error
      false
    end

    def given_edit(doc) = doc.editor
    def given_saved(editor) = editor.save
    def given_build = TinkerPdf::Builder.new
    def given_build20 = TinkerPdf::Builder.with_version(2, 0)
    def given_begin(builder, width, height) = builder.begin_page(width, height)
    def given_push(builder, page) = builder.push_page(page)
    def given_finish(builder) = builder.finish
    def given_tag(kind) = TinkerPdf::Tag.new(kind)
    def given_opened(page, tag) = page.open_tag(tag)
    def given_closed(page) = page.close_tag
    def given_trusting(certificate) = TinkerPdf::TrustAnchors.new.tap { |own| own.add(certificate) }
  end

  def initialize
    @text = String.new(encoding: Encoding::UTF_8)
  end

  # A call that is refused: its sentence and its error, which +letters+ say
  # what it is.
  def fails(letters)
    yield
  rescue TinkerPdf::Error => e
    raise if e.error.nil?

    show = TinkerPdf::Values.method(:show)
    line("[#{show.call(e.sentence, 't')}, #{show.call(e.error, letters)}]")
  else
    raise 'a call the script says fails does not'
  end

  # A call that may be refused: what it answers, or that. A live object is
  # +answer+, the number of its type, and anything else what +answer+ says.
  def tries(answer, letters)
    own = yield
  rescue TinkerPdf::Error => e
    fails(letters) { raise e }
  else
    line(answer.is_a?(Integer) ? "object #{answer}" : TinkerPdf::Values.show(own, answer))
  end

  def line(text)
    @text << text << "\n"
  end
end
