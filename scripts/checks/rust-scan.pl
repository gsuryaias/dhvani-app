#!/usr/bin/perl
# rust-scan.pl unsafe|logs <file.rs>...: run from the top of the checkout.
# Comments and the insides of strings are blanked first; every character stays where it was.
use strict;
use warnings;

# The only files that may call reveal(), and why. A prefix covers a folder or a file.
my @may_reveal = (
    'crates/core/src/contracts.rs',               # defines Spoken and joins words into it
    'crates/core/src/text/',                      # the text rules
    'crates/asr/src/mixed/',                      # respells and joins the words; logs nothing
    'crates/cli/src/speech/',                     # prints transcripts: that is the command
    'crates/cli/src/sim/',                        # prints what the simulated paste got
    'crates/platform/src/mac/paste',              # puts the words on the pasteboard
    'crates/platform/src/windows/paste',          # and on the Windows clipboard
    'crates/platform/src/windows/sequence.rs',
    'crates/platform/src/mac/setup',              # show the user their own words in the practice box
    'crates/platform/src/mac/settings/words.rs',  # and in the settings window's box
    'crates/platform/src/windows/setup_layout.rs',
);

# Files whose own values hold the words without a name saying so: a drawn page has the box's words in it. There,
# whatever logs, prints or panics is handed fixed words and `error`, and nothing else.
my @only_errors = (
    'crates/platform/src/mac/settings',           # settings.rs and the folder beside it
    'crates/platform/src/mac/draw.rs',            # paints a page
    'crates/platform/src/mac/scene.rs',           # what a page is made of
    'crates/platform/src/mac/sheet.rs',           # lays one out
    'crates/platform/src/mac/picture.rs',         # keeps one painted, when it stands beside the other windows
);

# The one write among them: draw.rs puts a painted page into a file the harness or the test build names, to be
# looked at. The shipped app does not call it. Only those arguments are let through.
my %painted_to_file = ('crates/platform/src/mac/draw.rs' => qr/^\s*to\s*,\s*png\s*\.\s*to_vec\s*\(\s*\)\s*\)$/);

sub blank { my $s = shift; $s =~ s/[^\n]/ /g; return $s }

sub code_only {
    my $src = shift;
    my $out = '';
    pos($src) = 0;
    while (pos($src) < length $src) {
        if ($src =~ m{\G(//[^\n]*)}gc) { $out .= blank($1); next }
        if ($src =~ m{\G/\*}gc) {    # Rust nests them
            my $depth = 1;
            $out .= '  ';
            while ($depth && pos($src) < length $src) {
                if    ($src =~ m{\G/\*}gc) { $depth++; $out .= '  ' }
                elsif ($src =~ m{\G\*/}gc) { $depth--; $out .= '  ' }
                else  { $src =~ m{\G(.)}gcs; $out .= blank($1) }
            }
            next;
        }
        if ($src =~ m{\G(b?r(\#*)".*?"\2)}gcs)            { $out .= '""' . blank(substr $1, 2); next }
        if ($src =~ m{\G(b?"(?:[^"\\]++|\\.)*+")}gcs)        { $out .= '""' . blank(substr $1, 2); next }
        if ($src =~ m{\G(b?'(?:[^'\\\n]|\\[^\n]+?)')}gc)  { $out .= blank($1); next }
        if ($src =~ m{\G([A-Za-z0-9_]+)}gc)               { $out .= $1; next }
        $src =~ m{\G(.)}gcs;
        $out .= $1;
    }
    return $out;
}

sub line_of { my ($text, $at) = @_; return 1 + (substr($text, 0, $at) =~ tr/\n//) }

# Where the bracket opened just before $from closes (one past it).
sub closing {
    my ($code, $from, $open) = @_;
    my $close = { '(' => ')', '[' => ']', '{' => '}' }->{$open};
    my ($depth, $i) = (1, $from);
    while ($i < length($code) && $depth) {
        my $c = substr $code, $i, 1;
        $depth++ if $c eq $open;
        $depth-- if $c eq $close;
        $i++;
    }
    return $i;
}

# Test code prints what it likes: blanks every `#[cfg(test)] mod` block.
sub without_tests {
    my $code = shift;
    while ($code =~ /\#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{/g) {
        my ($from, $to) = (pos $code, closing($code, pos $code, '{'));
        substr($code, $from, $to - $from) = blank(substr $code, $from, $to - $from);
        pos($code) = $to;    # changing the string forgot where the search was
    }
    return $code;
}

# What an expression is made of, without what it merely passes to other functions: `send(words)` gives back
# whatever send() returns, `format!("{}", words)` and `Some(words)` are still the words, and so is what
# `maybe.map_or("", |w| w.reveal())` gives.
sub made_of {
    my $expr = shift;
    my $at = 0;
    while ($at < length $expr) {
        pos($expr) = $at;
        last unless $expr =~ /\b([A-Za-z_]\w*)\s*(!?)\s*\(/g;
        my ($name, $from) = ($1, pos $expr);
        $at = $from;
        next if $name =~ /^(?:format|format_args|from|vec|Some|Ok)$/;
        my $to = closing($expr, $from, '(') - 1;
        next if $name =~ /^(?:map|map_or|map_or_else|and_then|filter_map|flat_map|then|unwrap_or_else)$/
            && substr($expr, $from, $to - $from) =~ /\|[^|]*\|[^;]*\breveal\b/s;
        substr($expr, $from, $to - $from) = blank(substr $expr, $from, $to - $from) if $to > $from;
    }
    return $expr;
}

# How many words there are, or a yes or no about them, is not the words.
my $measured = qr/\s*\.\s*(?:(?:len|count|char_count|is_empty)\s*\(\s*\)|(?:starts_with|ends_with|contains)\s*\([^()]*\))/;

sub mentions {
    my ($code, $names) = @_;
    $code =~ s/\b(?:\w+\s*\.\s*)+reveal\s*\(\s*\)(?:\s*\.\s*\w+\s*\([^()]*\))*?$measured//g;
    $code =~ s/\b\w+$measured//g;
    return 1 if $code =~ /\breveal\b/;
    return grep { $code =~ /(?<![\w.])\Q$_\E\b(?!\s*:(?!:))/ } keys %$names;
}

# Names written inside a format string: "{words}".
sub inline_names { return $_[0] =~ /(?<!\{)\{([a-z_]\w*)[:}]/g }

# The function bodies, so that a name stays within the function that gave it the words.
sub bodies {
    my $code = shift;
    my @bodies;
    while ($code =~ /\bfn\s+\w+/g) {
        my $after = pos $code;
        push @bodies, [$after, closing($code, pos $code, '{')] if $code =~ /\G[^{;]*\{/gc;
        pos($code) = $after;
    }
    return \@bodies;
}

# The names that hold the words at `$at`.
sub live {
    my ($names, $at) = @_;
    return { map { $_ => 1 } grep { grep { $_->[0] <= $at && $at < $_->[1] } @{ $names->{$_} } } keys %$names };
}

# Where the expression that starts at `$from` ends: at a `;`, or for `if let` and `for` at the block.
sub expression_end {
    my ($code, $from, $blockish) = @_;
    my ($depth, $i) = (0, $from);
    while ($i < length($code)) {
        my $c = substr $code, $i, 1;
        last if $depth == 0 && ($c eq ';' || $blockish && $c eq '{');
        $depth++ if $c =~ /[(\[{]/;
        $depth-- if $c =~ /[)\]}]/;
        last if $depth < 0;
        $i++;
    }
    return $i;
}

# Whether the expression is itself a yes or no: `a == b` outside any bracket.
sub is_comparison {
    my $expr = shift;
    return 0 if $expr =~ /\{|\b(?:if|match)\b/;
    my $depth = 0;
    while ($expr =~ /([(\[{])|([)\]}])|(==|!=)/g) {
        if    (defined $1) { $depth++ }
        elsif (defined $2) { $depth-- }
        elsif (!$depth)    { return 1 }
    }
    return 0;
}

# The names that were given the words: by `let`, `if let`, `for`, `=`, `push_str` and its like, a closure or a
# `match` arm that binds everything. `$source` is the same text with its strings.
sub tainted {
    my ($code, $source) = @_;
    my @given;    # [names, from, to]: they hold the words if the code from `from` to `to` does
    while ($code =~ /\b(?:(if|while)\s+)?(let|for)\s+([^=;{}]+?)\s*(?:(?<![<>!=])=(?!=)|\bin\b)/g) {
        my ($conditional, $keyword, $pattern, $from) = ($1, $2, $3, pos $code);
        $pattern =~ s/(?<!:):(?!:).*//s;    # a type annotation
        my @names = grep { /^[a-z_]/ && !/^(?:mut|ref|_)$/ } $pattern =~ /\b\w+\b/g;
        push @given, [\@names, $from, expression_end($code, $from, defined $conditional || $keyword eq 'for')];
    }
    while ($code =~ /(?<![\w.])([a-z_]\w*)\s*\+?=(?![=>])/g) {
        push @given, [[$1], pos $code, expression_end($code, pos $code, 0)];
    }
    while ($code =~ /\b([a-z_]\w*)\s*\.\s*(?:push_str|push|insert_str|extend)\s*\(/g) {
        push @given, [[$1], pos $code, closing($code, pos $code, '(')];
    }
    # A closure's arguments hold the words if the statement up to it does, and only until the closure ends.
    while ($code =~ /(?:[(,=]\s*&?\s*|\bmove\s+)\|([^|{};]*)\|/g) {
        my ($params, $after) = ($1, pos $code);
        my $at = $-[1] - 1;
        my $before = substr $code, 0, $at;
        # What is handed to these is an error, not the words.
        next if $before =~ /\b(?:map_err|or_else|unwrap_or_else|inspect_err)\s*\(\s*(?:move\s+)?$/;
        my $statement = 0;
        $statement = $+[0] while $before =~ /[;{}]/g;
        $params =~ s/:[^,]*//g;
        my @names = grep { !/^(?:mut|ref|_)$/ } $params =~ /\b[a-z_]\w*\b/g;
        push @given, [\@names, $statement, $at, expression_end($code, $after, 0)] if @names;
        pos($code) = $after;
    }
    while ($code =~ /\bmatch\s+([^{;]+?)\s*\{/g) {
        my ($from, $to, $body) = ($-[1], $+[1], pos $code);
        my $end = closing($code, $body, '{');
        my $arms = substr $code, $body - 1, $end - $body + 1;
        my @names = grep { !/^(?:_|true|false)$/ }
            $arms =~ /(?<=[{},])\s*(?:&\s*)?([a-z_]\w*)\s*(?=(?:if\b[^=]*?)?=>)/g;
        push @given, [\@names, $from, $to, $end] if @names;
        pos($code) = $body;
    }

    my $bodies = bodies($code);
    my %names;
    for (sort { $a->[1] <=> $b->[1] } @given) {
        my ($bound, $from, $to, $until) = @$_;
        next if $to <= $from;
        my $value = substr $code, $from, $to - $from;
        # `let same = a == b` only; in a closure's or a match's statement the `==` is about something else.
        next if !defined $until && is_comparison($value);
        my $known = live(\%names, $from);
        my @inline = $value =~ /\bformat(?:_args)?!/ ? inline_names(substr $source, $from, $to - $from) : ();
        next unless mentions(made_of($value), $known) || grep { $known->{$_} } @inline;
        my $end = $until // length $code;
        for my $body (@$bodies) {
            $end = $body->[1] if $body->[0] <= $from && $from < $body->[1] && $body->[1] < $end;
        }
        push @{ $names{$_} }, [$from, $end] for @$bound;
    }
    return \%names;
}

my $what = shift // '';
die "usage: rust-scan.pl unsafe|logs <files>\n" unless $what =~ /^(?:unsafe|logs)$/;

for my $file (@ARGV) {
    open my $h, '<', $file or die "$file: $!\n";
    local $/;
    my %code_of = (raw => <$h> // '');
    close $h;
    my $code = code_only($code_of{raw});

    if ($what eq 'unsafe') {
        while ($code =~ /\bunsafe\b/g) {
            print "unsafe: $file:", line_of($code, $-[0]), "\n";
        }
        next;
    }

    my $source = $code_of{raw};
    my $product = $file =~ m{(?:^|/)tests/} ? '' : without_tests($code);

    if (!grep { index($file, $_) == 0 } @may_reveal) {
        while ($product =~ /\breveal\b/g) {
            print "reveal() outside the files that may call it: $file:", line_of($product, $-[0]), "\n";
        }
    }

    # Everything that logs, prints, panics or becomes an error message, and whether it is handed the words:
    # reveal() itself, or a name that was given them.
    my $names = tainted($product, $source);
    my $sinks = qr/trace|debug|info|warn|error|event|span|(?:trace|debug|info|warn|error)_span|log|println|print
        |eprintln|eprint|dbg|write|writeln|panic|unreachable|todo|unimplemented|assert|assert_eq|assert_ne
        |debug_assert|debug_assert_eq|debug_assert_ne|anyhow|bail|ensure/x;
    # Calls that are not macros: notes and panics, error values, and writing to a file or a stream.
    my $calls = qr/(?:\.\s*|(?<![\w.]))\b(?:note|expect|expect_err|context|with_context)|\b\w*Error::\w+
        |\bErr|\bfs::write|\bwrite_all|\bwrite_fmt/x;
    while ($product =~ /(?:\b($sinks)!\s*([(\[{])|($calls)\s*(\())/g) {
        my ($macro, $open, $at) = (defined $1 ? $1 : $3, defined $2 ? $2 : $4, $-[0]);
        my $bang = defined $1 ? '!' : '';
        $macro =~ s/^\W+|!$//g;
        my ($from, $to) = (pos $product, closing($product, pos $product, $open));
        my $args = substr $product, $from, $to - $from;
        my $known = live($names, $from);
        my @inline = inline_names(substr $source, $from, $to - $from);
        if ((grep { index($file, $_) == 0 } @only_errors) && $macro !~ /^(?:Err|context|with_context)$|Error::/
            && !($macro eq 'fs::write' && $painted_to_file{$file} && $args =~ $painted_to_file{$file})) {
            if ((grep { $_ ne 'error' } $args =~ /(?<![\w])([A-Za-z_]\w*)\b/g) || grep { $_ ne 'error' } @inline) {
                print "more than an error in $macro$bang: $file:", line_of($product, $at), "\n";
            }
        }
        my $measured_only = $args;
        $measured_only =~ s/\b(?:\w+\s*\.\s*)+reveal\s*\(\s*\)(?:\s*\.\s*\w+\s*\([^()]*\))*?$measured//g;
        next unless $measured_only =~ /\breveal\b/ || mentions($args, $known) || grep { $known->{$_} } @inline;
        # dhvani-cli prints transcripts, and writes them to result files, on purpose. Logging them is still wrong.
        next if $macro =~ /^(?:print|println|fs::write|write_all)$/ && $file =~ m{(?:^|/)crates/cli/};
        print "transcript in $macro$bang: $file:", line_of($product, $at), "\n";
    }

    # Spoken must not be printable by accident.
    while ($code =~ /((?:\#\[[^\]]*\]\s*)+)(?:pub(?:\([^)]*\))?\s+)?struct\s+Spoken\b/g) {
        print "Spoken derives Debug: $file:", line_of($code, $-[0]), "\n" if $1 =~ /derive[^\]]*\bDebug\b/;
    }
    while ($code =~ /\bimpl\s+(?:(?:std|core)::fmt::|fmt::)?Display\s+for\s+Spoken\b/g) {
        print "Spoken implements Display: $file:", line_of($code, $-[0]), "\n";
    }
}
