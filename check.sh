#!/bin/zsh
# Dictates from WAV files through the whole app, without a window, microphone or clipboard.
# ./check.sh --network also downloads a language and dictates in it.
cd ${0:h}
bin=target/debug/yono
dir=$(mktemp -d)
tap='"type":"shortcut","chord":"alt+space"'
esc='"type":"shortcut","chord":"escape"'
got='"type":"wait","key":"entry-1"'

run() { # name, WAV, steps, settings
  mkdir -p $dir/$1
  [[ -n $4 ]] && print -r -- "$4" > $dir/$1/settings.json
  print -r -- "$3" > $dir/$1.json
  YONO_FAKE_MIC=$2 YONO_DATA_DIR=$dir/$1 $bin --script $dir/$1.json --snap $dir/$1.png > $dir/$1.log 2>&1
  print $? > $dir/$1.exit
}
run dictate $PWD/tests/fixtures/short.wav "[{\"t\":0.3,$tap},{\"t\":1,$tap},{\"t\":1.2,$got,\"wait_s\":10}]" &
# In the next two, the wait must run out: nothing may arrive.
run cancel $PWD/tests/fixtures/short.wav "[{\"t\":0.3,$tap},{\"t\":1,$esc},{\"t\":1.2,$got,\"wait_s\":3}]" &
run silence "" "[{\"t\":0.3,$tap},{\"t\":1,$tap},{\"t\":1.2,$got,\"wait_s\":3}]" &
run typed $PWD/tests/fixtures/short.wav "[{\"t\":0.3,$tap},{\"t\":2,$tap},{\"t\":2.2,$got,\"wait_s\":10}]" '{"typing":"by_sentence"}' &
run words $PWD/tests/fixtures/short.wav "[{\"t\":0.3,$tap},{\"t\":2,$tap},{\"t\":2.2,$got,\"wait_s\":10}]" '{"typing":"by_word"}' &
run instant $PWD/tests/fixtures/short.wav "[{\"t\":0.3,$tap},{\"t\":2,$tap},{\"t\":2.2,$got,\"wait_s\":10}]" '{"typing":"instant"}' &
run automatic $PWD/tests/fixtures/russian.wav "[{\"t\":0.3,$tap},{\"t\":1,$tap},{\"t\":1.2,$got,\"wait_s\":15}]" '{"language":"auto","languages":["en","ru"]}' &
click() { print -r -- "{\"t\":$1,\"type\":\"click\",\"key\":\"$2\"}" }
run names $PWD/tests/fixtures/names.wav "[$(click 0.3 nav-words),$(click 0.6 word),{\"t\":0.8,\"type\":\"type\",\"text\":\"Coolify, Umbrel\"},$(click 1.7 add-word),{\"t\":2,$tap},{\"t\":2.8,$tap},$(click 3 nav-history),{\"t\":3.2,$got,\"wait_s\":10}]" &
said="[{\"t\":0.3,$tap},{\"t\":1,$tap},{\"t\":1.2,$got,\"wait_s\":10}]"
sees="We moved from Heroku to Coolify. The Umbrel box is next."
YONO_FAKE_SCREEN=$sees run screen $PWD/tests/fixtures/names.wav $said &
YONO_FAKE_SCREEN=$sees run screen-off $PWD/tests/fixtures/names.wav $said '{"screen_names":false}' &
run scratch $PWD/tests/fixtures/scratch.wav "[{\"t\":0.3,$tap},{\"t\":2.5,$tap},{\"t\":2.7,$got,\"wait_s\":10}]" &
run scratch-typed $PWD/tests/fixtures/scratch.wav "[{\"t\":0.3,$tap},{\"t\":2.5,$tap},{\"t\":2.7,$got,\"wait_s\":10}]" '{"typing":"instant"}' &
if [[ $1 == --network ]]; then
  run download $PWD/tests/fixtures/french.wav "[{\"t\":0.3,\"type\":\"click\",\"key\":\"nav-languages\"},{\"t\":0.6,\"type\":\"click\",\"key\":\"find-language\"},{\"t\":0.8,\"type\":\"type\",\"text\":\"fren\"},{\"t\":1.2,\"type\":\"click\",\"key\":\"add-fr\"},{\"t\":1.4,\"type\":\"wait\",\"key\":\"language-fr\",\"wait_s\":60},{\"t\":1.6,$tap},{\"t\":2.4,$tap},{\"t\":2.6,\"type\":\"click\",\"key\":\"nav-history\"},{\"t\":2.8,$got,\"wait_s\":20}]" &
fi
wait

failed=0
check() { if eval $2; then print "ok      $1"; else print "FAILED  $1"; failed=1; fi }
check "speech reaches History" 'grep -qi "design review to thursday" $dir/dictate/history.json'
check "Escape cancels" 'grep -q "no element with key" $dir/cancel.log && [[ ! -e $dir/cancel/history.json ]]'
check "silence adds nothing" 'grep -q "no element with key" $dir/silence.log && [[ ! -e $dir/silence/history.json ]]'
check "typing by sentence keeps the whole text" 'grep -qi "design review to thursday afternoon.*before lunch" $dir/typed/history.json'
check "typing by word keeps the whole text" 'grep -qi "design review to thursday afternoon.*before lunch" $dir/words/history.json'
check "typing instantly keeps the whole text" 'grep -qi "design review to thursday afternoon.*before lunch" $dir/instant/history.json'
check "Russian is told from English" 'grep -q "[а-я]" $dir/automatic/history.json'
check "My Words are heard" 'grep -q "Coolify and Umbrel" $dir/names/history.json && grep -q "\"Umbrel\"" $dir/names/settings.json'
check "names on screen are heard" 'grep -q "Coolify and Umbrel" $dir/screen/history.json && ! grep -q Heroku -r $dir/screen'
check "and not with the switch off" 'grep -q "We deploy" $dir/screen-off/history.json && ! grep -q Coolify $dir/screen-off/history.json'
check "scratch that deletes a sentence" 'grep -q "\"text\": \"Let.s meet on Monday" $dir/scratch/history.json'
check "and one that was typed already" 'grep -q "\"text\": \"Let.s meet on Monday" $dir/scratch-typed/history.json'
[[ $1 == --network ]] && check "a downloaded language works" 'grep -qi "réunion" $dir/download/history.json && grep -q "\"auto\"" $dir/download/settings.json'
(( failed )) && print "Logs: $dir"
exit $failed
