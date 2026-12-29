#!/usr/bin/perl
# Test tones for the sound path, made and measured without the code under test.
#   tone.pl make   <out> <rate> <channels> <seconds> <hz> <amplitude> [silent seconds at the end]
#   tone.pl verify <16 kHz mono wav> <seconds>
# verify wants a 1 kHz tone of amplitude 0.5 and that length, loud from its first 10 ms to its last. It prints the
# measurements and exits 0, or what is wrong and exits 1.
use strict;
use warnings;

use constant { PI => 3.14159265358979, OUT => 16000, WANT_HZ => 1000, WANT_AMPLITUDE => 0.5 };

sub make {
    my ($path, $rate, $channels, $seconds, $hz, $amplitude, $silent) = @_;
    my $frames = int($rate * $seconds + 0.5);
    my $sound = $frames - int($rate * ($silent // 0) + 0.5);
    my @samples;
    for my $n (0 .. $frames - 1) {
        my $value = $n < $sound ? int(32767 * $amplitude * sin(2 * PI * $hz * $n / $rate)) : 0;
        push @samples, ($value) x $channels;
    }
    my $data = pack 's<*', @samples;
    open my $h, '>:raw', $path or die "$path: $!\n";
    print {$h} pack('a4 V a4 a4 V v v V V v v a4 V', 'RIFF', 36 + length $data, 'WAVE', 'fmt ', 16, 1, $channels,
        $rate, $rate * 2 * $channels, 2 * $channels, 16, 'data', length $data), $data;
    close $h or die "$path: $!\n";
}

sub samples_of {
    my ($path) = @_;
    open my $h, '<:raw', $path or die "$path: $!\n";
    local $/;
    my $all = <$h>;
    die "$path: not a WAV file\n" unless substr($all, 0, 4) eq 'RIFF' && substr($all, 8, 4) eq 'WAVE';
    my ($at, $data, $format_ok) = (12);
    while ($at + 8 <= length $all) {
        my ($id, $size) = unpack 'a4 V', substr($all, $at, 8);
        if ($id eq 'fmt ') {
            my (undef, $channels, $rate, undef, undef, $bits) = unpack 'v v V V v v', substr($all, $at + 8, 16);
            die "$path: want 16 kHz mono 16-bit, got $rate Hz, $channels channels, $bits bits\n"
                unless $channels == 1 && $rate == OUT && $bits == 16;
            $format_ok = 1;
        }
        $data = substr($all, $at + 8, $size) if $id eq 'data';
        $at += 8 + $size + ($size & 1);
    }
    die "$path: no sound in it\n" unless $format_ok && defined $data;
    return map { $_ / 32768 } unpack 's<*', $data;
}

sub decibels {
    my $sum = 0;
    $sum += $_ * $_ for @_;
    return $sum > 0 ? 10 * log($sum / @_) / log(10) : -999;
}

sub verify {
    my ($path, $seconds) = @_;
    my @s = samples_of($path);
    my @wrong;
    my $want = $seconds * OUT;
    push @wrong, sprintf('%d samples, want %d within 16', scalar @s, $want) if abs(@s - $want) > 16;
    die "$path: too short to measure\n" if @s < 4000;

    my @middle = @s[1600 .. $#s - 1600];
    my @up;
    for my $i (0 .. $#middle - 1) {
        my ($a, $b) = @middle[$i, $i + 1];
        push @up, $i - $a / ($b - $a) if $a < 0 && $b >= 0;
    }
    my $hz = @up > 1 ? (@up - 1) * OUT / ($up[-1] - $up[0]) : 0;
    push @wrong, sprintf('%.1f Hz, want %d within 1', $hz, WANT_HZ) if abs($hz - WANT_HZ) > 1;

    my $full = 20 * log(WANT_AMPLITUDE / sqrt(2)) / log(10);
    my $level = decibels(@middle);
    push @wrong, sprintf('level %.2f dB, want %.2f within 0.5', $level, $full) if abs($level - $full) > 0.5;
    for my $edge (['start', @s[0 .. 159]], ['end', @s[-160 .. -1]]) {
        my ($name, @part) = @$edge;
        my $here = decibels(@part);
        push @wrong, sprintf('the %s is %.1f dB, the tone %.1f', $name, $here, $full) if abs($here - $full) > 1.5;
    }
    if (@wrong) {
        print join('; ', @wrong), "\n";
        exit 1;
    }
    printf "%d samples, %.2f Hz, %.2f dB\n", scalar @s, $hz, $level;
}

my ($op, @args) = @ARGV;
if    (defined $op && $op eq 'make'   && @args >= 6) { make(@args) }
elsif (defined $op && $op eq 'verify' && @args == 2) { verify(@args) }
else  { die "usage: see the top of tone.pl\n" }
