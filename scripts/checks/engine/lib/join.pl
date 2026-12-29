#!/usr/bin/perl
# Joins FLEURS clips (32-bit float) into one 16-bit recording of an exact length.
#   join.pl <language folder with dev.tsv> <seconds> <out.wav>
# Takes the second clip of the list and every third after it.
use strict;
use warnings;

my ($folder, $seconds, $out) = @ARGV;
die "usage: see the top of join.pl\n" unless defined $out;
open my $list, '<', "$folder/dev.tsv" or die "join.pl: no list of clips\n";
my @names = map { (split /\t/)[1] } grep { /\t/ } <$list>;
my $want = $seconds * 16000;
my @samples;
for (my $at = 1; @samples < $want; $at += 3) {
    open my $h, '<:raw', "$folder/audio/dev/$names[$at % @names]" or die "join.pl: a clip is missing\n";
    local $/;
    my $all = <$h>;
    die "join.pl: not a float WAV file\n" unless substr($all, 20, 2) eq pack('v', 3);
    for (my $i = 12; $i + 8 <= length $all;) {
        my ($id, $size) = unpack 'a4 V', substr($all, $i, 8);
        push @samples, map { my $v = int($_ * 32768); $v > 32767 ? 32767 : $v < -32768 ? -32768 : $v }
            unpack 'f<*', substr($all, $i + 8, $size)
            if $id eq 'data';
        $i += 8 + $size + ($size & 1);
    }
}
my $data = pack 's<*', @samples[0 .. $want - 1];
open my $h, '>:raw', $out or die "join.pl: cannot write\n";
print {$h} pack('a4 V a4 a4 V v v V V v v a4 V',
    'RIFF', 36 + length $data, 'WAVE', 'fmt ', 16, 1, 1, 16000, 32000, 2, 16, 'data', length $data), $data;
close $h or die "join.pl: cannot write\n";
