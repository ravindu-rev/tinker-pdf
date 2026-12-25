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

  def initialize
    @text = String.new(encoding: Encoding::UTF_8)
  end

  def line(text)
    @text << text << "\n"
  end
end
