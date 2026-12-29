#!/usr/bin/perl
# Puts 16 kHz mono WAV files, 16-bit or 32-bit float, end to end as 16-bit, with a second of silence between each
# two.
#   concat.pl <out.wav> <in.wav>...
use strict;
use warnings;

my ($out, @in) = @ARGV;
die "usage: see the top of concat.pl\n" unless @in;
my @data;
for my $path (@in) {
    open my $h, '<:raw', $path or die "concat.pl: a recording is missing\n";
    local $/;
    my $all = <$h>;
    die "concat.pl: not a WAV file\n" unless substr($all, 0, 4) eq 'RIFF' && substr($all, 8, 4) eq 'WAVE';
    my ($found, $float);
    # say puts a padding chunk before the sound, so walk the chunks.
    for (my $at = 12; $at + 8 <= length $all;) {
        my ($id, $size) = unpack 'a4 V', substr($all, $at, 8);
        if ($id eq 'fmt ') {
            my ($format, $channels, $rate, undef, undef, $bits) = unpack 'v v V V v v', substr($all, $at + 8, 16);
            $float = $format == 3 && $bits == 32;
            die "concat.pl: want 16 kHz mono, 16-bit or float\n"
                unless $channels == 1 && $rate == 16000 && ($bits == 16 || $float);
        }
        $found = substr($all, $at + 8, $size) if $id eq 'data';
        $at += 8 + $size + ($size & 1);
    }
    die "concat.pl: no sound in a recording\n" unless defined $found && length $found;
    $found = pack 's<*', map { my $v = int($_ * 32768); $v > 32767 ? 32767 : $v < -32768 ? -32768 : $v }
        unpack 'f<*', $found
        if $float;
    push @data, $found;
}
my $data = join "\0" x 32000, @data;
open my $h, '>:raw', $out or die "concat.pl: cannot write\n";
print {$h} pack('a4 V a4 a4 V v v V V v v a4 V',
    'RIFF', 36 + length $data, 'WAVE', 'fmt ', 16, 1, 1, 16000, 32000, 2, 16, 'data', length $data), $data;
