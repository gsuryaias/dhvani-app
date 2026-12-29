#!/usr/bin/perl
# run-with-timeout.pl <seconds> <result file> <command> [args...]
# Runs the command in its own process group, so that whatever it started is
# stopped with it. Writes "<exit> <signal> <timed out 0|1> <seconds>".
use strict;
use warnings;
use POSIX ();
use Time::HiRes qw(time);

my ($limit, $result, @cmd) = @ARGV;
die "usage: run-with-timeout.pl <seconds> <result file> <command...>\n" unless @cmd;

my $start = time;
my $pid   = fork();
die "fork: $!\n" unless defined $pid;
if ($pid == 0) {
    setpgrp(0, 0);
    { exec { $cmd[0] } @cmd; }
    print STDERR "error: cannot run it: $!\n";
    POSIX::_exit(126);
}
setpgrp($pid, $pid);

my $timed_out = 0;
local $SIG{ALRM} = sub { $timed_out = 1; kill 'TERM', -$pid; sleep 2; kill 'KILL', -$pid; };
for my $s (qw(INT TERM HUP)) {
    $SIG{$s} = sub { kill 'TERM', -$pid; sleep 1; kill 'KILL', -$pid; exit 130 };
}
alarm $limit;
while (1) {
    my $r = waitpid($pid, 0);
    last if $r == $pid;
    die "waitpid: $!\n" if $r == -1 && !$!{EINTR};
}
my $status = $?;
alarm 0;
kill 'KILL', -$pid;    # anything the command left behind

open my $h, '>', $result or die "$result: $!\n";
printf {$h} "%d %d %d %.1f\n", $status >> 8, $status & 127, $timed_out, time - $start;
close $h or die "$result: $!\n";
