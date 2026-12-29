#!/usr/bin/perl
# Small operations on 16 kHz mono 16-bit WAV files, for test clips.
#   wav.pl seconds    <in>
#   wav.pl starts-loud <in>              exit 0 if speech is in the first 10 ms
#   wav.pl silence    <out> <seconds>
#   wav.pl noise      <out> <seconds>    faint hiss, the same every time
#   wav.pl trim-start <in> <out>         cut until speech starts at the first sample
#   wav.pl cut-start  <in> <out> <seconds>
#   wav.pl pad-to     <in> <out> <seconds>
#   wav.pl repeat     <in> <out> <seconds>
use strict;
use warnings;

use constant { RATE => 16000, LOUD => 600 };

sub read_wav {
    my ($path) = @_;
    open my $h, '<:raw', $path or die "$path: $!\n";
    local $/;
    my $all = <$h>;
    close $h;
    die "$path: not a WAV file\n" unless substr($all, 0, 4) eq 'RIFF' && substr($all, 8, 4) eq 'WAVE';
    my ($at, $data, $fmt_ok) = (12);
    # say puts a padding chunk before the sound, so walk the chunks.
    while ($at + 8 <= length $all) {
        my ($id, $size) = unpack 'a4 V', substr($all, $at, 8);
        if ($id eq 'fmt ') {
            my ($format, $channels, $rate, undef, undef, $bits) = unpack 'v v V V v v', substr($all, $at + 8, 16);
            die "$path: want 16 kHz mono 16-bit\n"
                unless ($format == 1 || $format == 0xFFFE) && $channels == 1 && $rate == RATE && $bits == 16;
            $fmt_ok = 1;
        }
        $data = substr($all, $at + 8, $size) if $id eq 'data';
        $at += 8 + $size + ($size & 1);
    }
    die "$path: no sound in it\n" unless $fmt_ok && defined $data && length $data;
    return $data;
}

sub write_wav {
    my ($path, $data) = @_;
    open my $h, '>:raw', $path or die "$path: $!\n";
    print {$h} pack('a4 V a4 a4 V v v V V v v a4 V',
        'RIFF', 36 + length $data, 'WAVE', 'fmt ', 16, 1, 1, RATE, RATE * 2, 2, 16, 'data', length $data), $data;
    close $h or die "$path: $!\n";
}

sub bytes_for { return 2 * int($_[0] * RATE + 0.5) }

my ($op, @a) = @ARGV;
die "usage: see the top of wav.pl\n" unless defined $op && @a;

if ($op eq 'seconds') {
    printf "%.3f\n", length(read_wav($a[0])) / 2 / RATE;
}
elsif ($op eq 'starts-loud') {
    exit((grep { abs($_) >= LOUD } unpack 's<160', read_wav($a[0])) ? 0 : 1);
}
elsif ($op eq 'silence') {
    write_wav($a[0], "\0" x bytes_for($a[1]));
}
elsif ($op eq 'noise') {
    my $x = 1;
    my @s = map { $x = ($x * 75 + 74) % 65537; ($x % 33) - 16 } 1 .. bytes_for($a[1]) / 2;
    write_wav($a[0], pack 's<*', @s);
}
elsif ($op eq 'trim-start') {
    my @s = unpack 's<*', read_wav($a[0]);
    shift @s while @s && abs($s[0]) < LOUD;
    die "$a[0]: nothing loud in it\n" unless @s;
    write_wav($a[1], pack 's<*', @s);
}
elsif ($op eq 'cut-start') {
    write_wav($a[1], substr(read_wav($a[0]), bytes_for($a[2])));
}
elsif ($op eq 'pad-to') {
    my $data = read_wav($a[0]);
    my $short = bytes_for($a[2]) - length $data;
    $data .= "\0" x $short if $short > 0;
    write_wav($a[1], $data);
}
elsif ($op eq 'repeat') {
    my $data = read_wav($a[0]);
    my $want = bytes_for($a[2]);
    write_wav($a[1], $data x (int($want / length $data) + 1));
}
else {
    die "unknown operation $op\n";
}
