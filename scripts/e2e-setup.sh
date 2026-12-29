# shellcheck shell=bash
# The setup window's scenarios of e2e-mac.sh, which sources this file: `setup` and `setup-until-done`. What they
# use is defined there.

# The setup window's events against files served from a folder: progress, cancel, resume, a broken
# connection, a bad file, "Start Now", and the practice box.
s_setup() {
  local source catalog done_before i expect
  need_app
  need_clips en-1
  need_cli
  need_models
  source=$CHECK_TMP/source
  catalog=$CHECK_TMP/models.toml
  served_files "$source" "$catalog"

  new_app_folder --empty
  # Opened by hand: a start at login would leave the window away.
  start_app DHVANI_E2E_PLAIN_START=1 DHVANI_E2E_CATALOG="$catalog" DHVANI_E2E_SOURCE="$source" \
    DHVANI_E2E_BOARD="dev.dhvani.test.setup.$$"
  BOARD=dev.dhvani.test.setup.$$
  app "pace fast" >/dev/null
  for i in $(seq 50); do [ "$(setup_state open)" = true ] && break; sleep 0.1; done
  [ "$(setup_state step)" = Languages ] || fail "the first run did not open the setup window at the languages"
  app "setup tick te off" >/dev/null
  app "setup tick hi off" >/dev/null

  # Before the download a press says why it cannot listen.
  press_and_release
  app pills | grep -q '^Problem\|^Downloading' || fail "a press with nothing downloaded said nothing"

  printf '6000000\n' >"$source/rate"
  app "setup download" >/dev/null
  for i in $(seq 100); do
    case $(setup_state download) in "running "[1-9]*) break ;; esac
    sleep 0.1
  done
  case $(setup_state download) in "running "[1-9]*) ;; *) fail "no progress: $(setup_state download)" ;; esac
  app "setup cancel" >/dev/null
  [ "$(setup_state download)" = not-started ] || fail "cancel left: $(setup_state download)"
  sleep 0.5
  if app menu | grep -q 'Downloading'; then fail "after Cancel the menu still shows a download"; fi

  touch "$source/fail"
  app "setup download" >/dev/null
  for i in $(seq 100); do case $(setup_state download) in stopped*) break ;; esac; sleep 0.1; done
  case $(setup_state download) in
    "stopped "*"could not connect"*) ;;
    *) fail "a broken connection shows as: $(setup_state download)" ;;
  esac
  app menu | grep -q 'download stopped' || fail "the menu does not say the download stopped: $(app menu | head -n 1)"
  if app menu | grep -q 'Downloading'; then fail "the menu still shows a download that stopped"; fi
  done_before=$(setup_state download | sed -n 's|^stopped \([0-9]*\)/.*|\1|p')
  [ "$done_before" -gt 0 ] || fail "nothing of the cancelled download was kept"
  rm "$source/fail"

  # A file that is not what it should be is refused, and fetched again.
  cp "$source/tinylid.bin.gz" "$source/good.gz"
  printf 'x' | dd of="$source/tinylid.bin.gz" bs=1 seek=100 conv=notrunc 2>/dev/null
  rm -f "$E2E/models/tinylid.bin.gz".*.part "$E2E/models/tinylid.bin" "$E2E/models/tinylid.bin.sha256"
  rm "$source/rate"
  app "setup retry" >/dev/null
  for i in $(seq 100); do case $(setup_state download) in stopped*) break ;; finished) break ;; esac; sleep 0.1; done
  case $(setup_state download) in
    stopped*) ;;
    *) fail "a wrong file shows as: $(setup_state download)" ;;
  esac
  cp "$source/good.gz" "$source/tinylid.bin.gz"
  if breaking; then
    printf 'x' | dd of="$source/en-ru-uk.tzf.gz" bs=1 seek=100 conv=notrunc 2>/dev/null
    rm -f "$E2E/models/en-ru-uk.tzf" "$E2E/models/en-ru-uk.tzf.sha256" "$E2E/models/en-ru-uk.tzf.gz".*.part
  fi
  app "setup retry" >/dev/null
  wait_loaded en
  for i in $(seq 100); do [ "$(setup_state step)" = FirstWords ] && break; sleep 0.1; done
  [ "$(setup_state step)" = FirstWords ] || fail "after the download the window is at $(setup_state step)"
  [ "$(setup_state download)" = finished ] || fail "download: $(setup_state download)"

  # The practice box takes the text directly: no clipboard, no paste.
  board_set earlier
  expect=$(expect_of en-1)
  dictate en-1
  i=$(setup_state practice_chars)
  [ "$i" -ge "${#expect}" ] || fail "the practice box holds $i characters, not the ${#expect} said"
  board_holds earlier
  # Pasting is still to be allowed: the step is taken, and nothing moves on by itself.
  app "perm paste notasked" >/dev/null
  app "setup continue" >/dev/null
  [ "$(setup_state step)" = Pasting ] || fail "continue did not go to pasting"
  [ -z "$(app asked)" ] || fail "something was asked for without a click: $(app asked)"
  app "setup open-settings paste" >/dev/null
  [ "$(setup_state card)" = true ] || fail "the click did not turn the window into the card"
  [ "$(app asked | grep -c '^ask Paste')" = 1 ] || fail "the first click did not ask"
  [ "$(app asked | grep -c '^open Paste')" = 1 ] || fail "the first click did not open the settings"
  app "setup open-settings paste" >/dev/null
  [ "$(app asked | grep -c '^ask Paste')" = 1 ] || fail "asked for pasting more than once"
  [ "$(app asked | grep -c '^open Paste')" = 2 ] || fail "the second click did not open the settings"
  # The window's own clock sees what has been allowed since.
  app "allowed-apps Notes" >/dev/null
  app "setup look" >/dev/null
  [ "$(setup_state listed_apps)" = Notes ] || fail "the app macOS names is not shown: $(setup_state listed_apps)"
  app "perm paste allowed" >/dev/null
  app "setup continue" >/dev/null
  [ "$(setup_state step)" = Ready ] || fail "the card's Continue went to $(setup_state step)"
  [ "$(setup_state card)" = false ] || fail "the last page is still the card"
  app "setup done" >/dev/null
  [ "$(setup_state open)" = false ] || fail "Done did not close the window"
  wait_for wake false
  stop_app

  # "Start Now": the languages that are there can be used while another is missing.
  rm -rf "$E2E/support"
  printf '%s\n' 'languages = ["en", "te"]' >"$E2E/config-start-now"
  mkdir -p "$E2E/support"
  cp "$E2E/config-start-now" "$E2E/support/config.toml"
  start_app DHVANI_E2E_CATALOG="$catalog" DHVANI_E2E_SOURCE="$source" DHVANI_E2E_BOARD="$BOARD"
  app "pace fast" >/dev/null
  wait_loaded en
  app "settings add" >/dev/null
  app "setup download" >/dev/null
  for i in $(seq 100); do case $(setup_state download) in stopped*) break ;; esac; sleep 0.1; done
  case $(setup_state download) in stopped*404*) ;; *) fail "a missing file shows as: $(setup_state download)" ;; esac
  app "setup start-now" >/dev/null
  [ "$(setup_state step)" = FirstWords ] || fail "Start Now did not go on"
  dictate en-1
  [ "$(setup_state practice_chars)" -ge "${#expect}" ] || fail "English does not work while Telugu is missing"
  stop_app
  _board release "$BOARD"
  ok "download progress, cancel, resume, errors, Start Now and the practice box work from a folder"
}

# The setup window opens by itself at every start the person makes until Done has been pressed once, and then
# never again. A start at login leaves it away.
s_setup_until_done() {
  local by_hand=DHVANI_E2E_PLAIN_START=1 login=() first
  need_app
  need_clips en-1
  need_cli
  BOARD=dev.dhvani.test.until.$$
  new_app_folder
  # Spoiled, the start meant to be the login's is one by hand.
  if breaking; then login=("$by_hand"); fi
  start_app DHVANI_E2E_BOARD="$BOARD" DHVANI_E2E_PERM=paste=notasked ${login[@]+"${login[@]}"}
  wait_loaded
  sleep 0.5
  first=$(app menu | sed -n 1p)
  { [ "$(setup_state open)" = false ] && case $first in *'Setup is not finished'*) true ;; *) false ;; esac; } ||
    problem "a start at login: the setup window open is $(setup_state open), and the menu says $first"
  stop_app
  start_app "$by_hand" DHVANI_E2E_BOARD="$BOARD" DHVANI_E2E_PERM=paste=notasked
  wait_loaded
  window_shows Pasting || fail "with all but pasting done, the window did not open there"
  # Closed half way, and quit: it comes back, at what is still to do.
  app "setup closed" >/dev/null
  stop_app
  start_app "$by_hand" DHVANI_E2E_BOARD="$BOARD" DHVANI_E2E_PERM=microphone=notasked
  wait_loaded
  window_shows Microphone || fail "after quitting half way the window did not open at the microphone step"
  # "Not now" goes on, and on the last page, which is not ready, leaves the setup unfinished.
  app "setup later" >/dev/null
  [ "$(setup_state step)" = Ready ] || fail "Not now went to $(setup_state step)"
  app "setup later" >/dev/null
  [ "$(setup_state open)" = false ] || fail "Not now on the last page did not close the window"
  stop_app
  start_app "$by_hand" DHVANI_E2E_BOARD="$BOARD"
  wait_loaded
  window_shows Ready || fail "with everything done and Done never pressed, the window did not open"
  app "setup done" >/dev/null
  [ "$(setup_state open)" = false ] || fail "Done did not close the window"
  stop_app
  if breaking; then rm "$E2E/support/setup-done"; fi
  start_app "$by_hand" DHVANI_E2E_BOARD="$BOARD" DHVANI_E2E_PERM=microphone=notasked
  wait_loaded
  sleep 0.5
  [ "$(setup_state open)" = false ] || problem "after Done the window opened by itself again"
  stop_app
  _board release "$BOARD"
  verdict 2
  ok "the setup window opens at each start by hand at the step that is left, until Done; at login it stays away"
}
