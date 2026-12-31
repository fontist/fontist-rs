# frozen_string_literal: true

# Generates the Ruby-tier conformance goldens for the fontist-rs kernels over
# the fontist/formulas corpus. The goldens are implementation-independent:
# every decision is produced by the Ruby gem (FONTIST_PURE_RUBY=1 forces the
# Ruby reference tier), never by the Rust code under test.
#
# Usage (from a git checkout of the fontist gem with its bundle installed):
#
#   FONTIST_PURE_RUBY=1 \
#   FONTIST_PATH="$(mktemp -d)" \
#   CORPUS=/path/to/fontist/formulas/Formulas \
#   OUT=crates/fontist/tests/goldens/corpus_goldens.json \
#   bundle exec ruby scripts/generate_corpus_goldens.rb
#
# Decisions captured per formula:
#   - declared:   the formula's declared weights (`[family, type, weight]`)
#   - weights_for: `Fontist::Font.weights_for(family)` over the formula's
#                  synthetic located entries (paths prefixed /nonexistent/ so
#                  OS/2 reads are absent and name/declaration resolutions show)
#   - manifest:   `Fontist::ManifestFont#group_paths` under six FormatSpecs
#   - plan:       `FontInstaller`'s named-instance/sibling/instancing plan for
#                 a weights request derived from the formula
# Plus direct `canonical_for` / `pure_weight_name?` tables over the corpus
# vocabulary, readable full-decision samples for representative formulas, and
# a SHA-256 digest per formula (plus one aggregate digest) so the whole corpus
# is covered without a multi-megabyte fixture.

require "digest"
require "json"
require "set"
require "tmpdir"

ENV["FONTIST_PURE_RUBY"] = "1"
ENV["FONTIST_PATH"] ||= Dir.mktmpdir("fontist-goldens-home")

require "fontist"

CORPUS = ENV.fetch("CORPUS")
OUT = ENV.fetch("OUT")
CORPUS_REPOSITORY = "fontist/formulas"
CORPUS_COMMIT = ENV.fetch("CORPUS_COMMIT", `git -C "#{CORPUS}" rev-parse HEAD 2>/dev/null`.strip)

SAMPLES = [
  "work_sans.yml",
  "noto_sans_ext.yml",
  "google/source_sans_3.yml",
  "cinderella.yml",
  "cleartype.yml",
  "google/inter.yml",
  "noto_sans_cjk.yml",
  "macos/al_bayan.yml",
].freeze

SPECS = {
  "default" => {},
  "variable" => { variable: true },
  "all_variants" => { all_variants: true },
  "prefer_variable" => { prefer_variable: true },
}.freeze

# Ruby's Fontist::SystemFont lookups read the three installed-font indexes.
# The goldens run over formula-derived synthetic entries, so the indexes are
# replaced by one collection-backed fake (fontist index) and two empty fakes
# (user/system): Fontist::SystemFont.find_styles,
# typographic_family_cuts and sibling_family_cuts then execute the gem's own
# lookup code over exactly these entries in index order.
$golden_coll = Fontist::SystemIndexFontCollection.new
$golden_coll.read_only_mode
$golden_entries = []

fake_all = Object.new
fake_all.define_singleton_method(:find) do |font, style, format_spec: nil|
  $golden_coll.find(font, style, format_spec: format_spec)
end
fake_all.define_singleton_method(:fonts) { $golden_entries }

fake_empty = Object.new
fake_empty.define_singleton_method(:find) { |_font, _style, format_spec: nil| nil }
fake_empty.define_singleton_method(:fonts) { [] }

[Fontist::Indexes::FontistIndex, Fontist::Indexes::UserIndex,
 Fontist::Indexes::SystemIndex].each_with_index do |klass, index|
  fake = index.zero? ? fake_all : fake_empty
  klass.define_singleton_method(:instance) { fake }
end

$golden_formula = nil
Fontist::Formula.define_singleton_method(:find_by_key_or_name) do |_name|
  $golden_formula
end

def install_entries(entries)
  $golden_entries = entries
  $golden_coll.fonts = entries
  $golden_coll.invalidate_lookups!
end

def entries_for(formula)
  formula.all_fonts.flat_map do |family|
    family.styles.map do |style|
      Fontist::SystemIndexFont.new(
        path: "/nonexistent/#{style.font}",
        full_name: style.full_name.to_s,
        family_name: style.family_name.to_s,
        preferred_family_name: style.preferred_family_name,
        preferred_subfamily_name: style.preferred_type,
        subfamily: style.type.to_s,
        format: Array(style.formats).first,
        variable_font: style.variable_font?,
        variable_axes: Array(style.variable_axes),
      )
    end
  end
end

def canon(value, out)
  case value
  when nil then out << "n"
  when true then out << "t"
  when false then out << "f"
  when Integer then out << "i#{value};"
  when String then out << "s#{value.bytesize}:#{value}"
  when Array
    out << "a#{value.size}:["
    value.each_with_index do |item, index|
      out << "," if index.positive?
      canon(item, out)
    end
    out << "]"
  else
    raise "unsupported golden value #{value.class}"
  end
end

def digest_of(decision)
  text = +""
  canon(decision, text)
  Digest::SHA256.hexdigest(text)
end

def requested_weights(formula, family, pure_names)
  base = family.downcase
  declared = []
  siblings = []
  formula.all_fonts.flat_map(&:styles).each do |style|
    weight = style.weight&.to_i
    declared << weight if weight
    suffix = style.family_name.to_s.downcase.delete_prefix("#{base} ")
    pure_names << suffix
    next if weight || style.variable_font?

    next unless Fontist::Weights.pure_weight_name?(suffix)

    siblings << Fontist::Weights.canonical_for(suffix)
  end
  (declared + siblings + [650]).uniq.sort
end

def manifest_decisions(formula, families)
  families.map do |family|
    specs = SPECS.map do |key, attrs|
      manifest = Fontist::ManifestFont.new(name: family, styles: [], **attrs)
      groups = manifest.group_paths(locations: false)
      [
        key,
        groups.map do |(label, weight), details|
          [label, weight, details["full_name"], details["paths"]]
        end,
      ]
    end
    [family, specs]
  end
end

def weights_for_decisions(formula, families)
  $golden_formula = formula
  families.map do |family|
    cuts = Fontist::Font.weights_for(family)
    [family, cuts.map { |cut| [cut[:family], cut[:style], cut[:path], cut[:weight]] }]
  end
end

def plan_decisions(formula, families, pure_names)
  families.map do |family|
    requested = requested_weights(formula, family, pure_names)
    installer = Fontist::FontInstaller.new(formula, font_name: family)
    named = installer.send(:named_instance_styles, requested)
    siblings = installer.send(:sibling_instance_styles, requested)
    satisfied = named.filter_map(&:weight) +
                siblings.filter_map do |style|
                  Fontist::Weights.canonical_for(installer.send(:instance_suffix, style)).to_i
                end
    remaining = (requested - satisfied).map(&:to_i)
    variable_styles = installer.send(:variable_styles)
    if variable_styles.empty?
      instances = []
      unreachable = remaining
    else
      instances = remaining.flat_map do |weight|
        variable_styles.map do |style|
          [style.family_name.to_s, style.type.to_s, style.font, style.source_font, weight]
        end
      end
      unreachable = []
    end
    styles = (named + siblings).map do |style|
      weight = style.weight ||
               Fontist::Weights.canonical_for(installer.send(:instance_suffix, style))
      [style.family_name.to_s, style.type.to_s, style.font, style.source_font, weight]
    end
    [family, requested, [styles, instances, unreachable]]
  end
end

files = Dir[File.join(CORPUS, "**/*.yml")].sort
digests = {}
samples = {}
canonical_names = Set.new
pure_names = Set.new

files.each do |path|
  relative = path.delete_prefix("#{CORPUS}/")
  formula = Fontist::Formula.from_file(path, cache: false)
  unless formula
    warn "skipping unreadable formula #{relative}"
    next
  end

  install_entries(entries_for(formula))
  all_styles = formula.all_fonts.flat_map(&:styles)
  all_styles.each do |style|
    canonical_names << style.type.to_s
    canonical_names << style.preferred_type.to_s if style.preferred_type
    pure_names << style.family_name.to_s
  end
  families = formula.all_fonts.map(&:name).compact.uniq

  declared = all_styles.select(&:weight).map do |style|
    [style.family_name.to_s.downcase, style.type.to_s.downcase, style.weight]
  end
  weights_for = weights_for_decisions(formula, families)
  manifest = manifest_decisions(formula, families)
  plan = plan_decisions(formula, families, pure_names)

  decision = [declared, weights_for, manifest, plan]
  digests[relative] = digest_of(decision)
  samples[relative] = decision if SAMPLES.include?(relative)
  $stderr.puts "goldens: #{relative}" if (digests.size % 250).zero?
end

corpus_digest = Digest::SHA256.new
digests.keys.sort.each do |relative|
  corpus_digest << relative << "\n" << digests[relative] << "\n"
end

golden = {
  "corpus" => {
    "repository" => CORPUS_REPOSITORY,
    "commit" => CORPUS_COMMIT,
    "formula_count" => digests.size,
  },
  "specs" => SPECS.keys,
  "canonical_for" => canonical_names.to_a.sort.map do |name|
    [name, Fontist::Weights.canonical_for(name)]
  end,
  "pure_weight_name" => pure_names.to_a.sort.map do |name|
    [name, Fontist::Weights.pure_weight_name?(name)]
  end,
  "samples" => samples,
  "digests" => digests,
  "corpus_sha256" => corpus_digest.hexdigest,
}

File.write(OUT, JSON.pretty_generate(golden))
warn "goldens: wrote #{OUT} (#{digests.size} formulas, #{File.size(OUT)} bytes)"
