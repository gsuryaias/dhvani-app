#!/bin/bash
# Creates the test clips with macOS `say` in $DHVANI_CACHE/speech, with a text
# file beside each clip. A clip is made again only when it is missing or when
# its text, voice or shaping changed. Never commit the audio.
# Generated speech shows that the path works. It says nothing about accuracy.
# Exit 0: all clips are there. 77: `say` or a voice is missing.
set -euo pipefail
# shellcheck source=checks/lib.sh
. "$(cd "$(dirname "$0")" && pwd -P)/checks/lib.sh"

command -v say >/dev/null 2>&1 || blocked "say is missing, test speech needs macOS"
DIR=$DHVANI_CACHE/speech
mkdir -p "$DIR"
make_tmp
WORK=""
trap 'rm -rf "$CHECK_TMP" "$WORK"' EXIT
# Beside the clips, so that the final mv is one step. Sessions share this folder.
WORK=$(mktemp -d "$DIR/.making.XXXXXX")
made=0

current() { # current <name> <spec>
  [ -s "$DIR/$1.wav" ] && [ -s "$DIR/$1.txt" ] && [ -f "$DIR/$1.spec" ] && [ "$(cat "$DIR/$1.spec")" = "$2" ]
}

publish() { # publish <name> <spec> <text>; the clip is at $WORK/<name>.wav
  printf '%s\n' "$3" >"$WORK/$1.txt"
  printf '%s\n' "$2" >"$WORK/$1.spec"
  rm -f "$DIR/$1.spec"
  mv "$WORK/$1.wav" "$DIR/$1.wav"
  mv "$WORK/$1.txt" "$DIR/$1.txt"
  mv "$WORK/$1.spec" "$DIR/$1.spec"
  made=$((made + 1))
}

# spoken <name> <voice> <pad to seconds, or 0> <text>
spoken() {
  local name=$1 voice=$2 pad=$3 text=$4 spec seconds
  spec="v1 say voice=$voice pad=$pad text=$text"
  current "$name" "$spec" && return 0
  say -v "$voice" --file-format=WAVE --data-format=LEI16@16000 -o "$WORK/$name.wav" "$text" </dev/null ||
    blocked "say cannot use the voice $voice. Add it in System Settings, Accessibility, Spoken Content"
  if [ "$pad" != 0 ]; then
    seconds=$(wav seconds "$WORK/$name.wav")
    awk -v s="$seconds" -v p="$pad" 'BEGIN { exit !(s > p * 1.05 || s < p * 0.6) }' &&
      echo "note: $name is $seconds s of speech, wanted about $pad s. Change its text" >&2
    wav pad-to "$WORK/$name.wav" "$WORK/$name.wav" "$pad"
  fi
  publish "$name" "$spec" "$text"
}

# from_clip <name> <source>: speech that starts at the very first sample.
from_clip() {
  local name=$1 source=$2 spec
  spec="v1 trim-start of: $(cat "$DIR/$source.spec")"
  current "$name" "$spec" && return 0
  wav trim-start "$DIR/$source.wav" "$WORK/$name.wav"
  publish "$name" "$spec" "$(cat "$DIR/$source.txt")"
}

# quiet <name> <silence|noise> <seconds>
quiet() {
  local name=$1 spec="v1 $2 $3 s"
  current "$name" "$spec" && return 0
  wav "$2" "$WORK/$name.wav" "$3"
  publish "$name" "$spec" "(no speech)"
}

spoken en-short Samantha 0 "Send it to me today."
spoken en-1 Samantha 0 "Please send the report to the whole team by tomorrow morning."
spoken en-10s Samantha 10 "The weather was lovely this morning, so we walked to the market and bought fresh vegetables. After lunch I want to finish the slides and share them with everyone."
spoken en-in-1 Rishi 0 "Can you check the numbers once more before we share them with the customer?"
spoken en-in-2 Tara 0 "We will meet at the office on Monday and plan the work for next week."
spoken en-in-10s Aman 10 "I have looked at the plan and it seems good to me. Let us start with the smaller tasks this week and keep the difficult one for after the holiday."
spoken te-1 Geeta 0 "రేపు ఉదయం మనం ఆఫీసులో కలుసుకొని ఈ పని గురించి మాట్లాడదాం."
spoken te-10s Geeta 10 "ఈ రోజు వాతావరణం చాలా బాగుంది. సాయంత్రం మనం అందరం కలిసి తోటలో నడుద్దాం. తర్వాత ఇంటికి వెళ్ళి భోజనం చేసి పుస్తకం చదువుదాం."
spoken hi-short Lekha 0 "कल सुबह बात करेंगे।"
spoken hi-1 Lekha 0 "कल सुबह हम कार्यालय में मिलकर इस काम के बारे में बात करेंगे।"
spoken hi-10s Lekha 10 "आज मौसम बहुत अच्छा है। शाम को हम सब मिलकर बगीचे में घूमने चलेंगे। उसके बाद घर जाकर खाना खाएँगे और किताब पढ़ेंगे।"
from_clip en-first-sample en-short
from_clip hi-first-sample hi-short
quiet silence-3s silence 3
quiet noise-3s noise 3

echo "speech clips ready in $(short_path "$DIR") ($made made)"
