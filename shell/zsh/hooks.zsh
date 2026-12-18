# OSC 133 (prompt, command, exit) and OSC 7 (folder). Prepended, not appended:
# add-zsh-hook would run us last, after other precmd hooks had already replaced $?.
if [[ -n ${__myterm_hooks:-} ]]; then
  return 0
fi
typeset -g __myterm_hooks=1

__myterm_emit() {
  print -n -- "$1"
}

# Percent-encode bytes that would break the OSC 7 URL. UTF-8 is left as-is.
__myterm_encode() {
  local i c out=""
  for (( i = 1; i <= $#1; i++ )); do
    c=${1[i]}
    case $c in
      [%$'\e'$'\a'$'\n'$'\r'[:space:]\#\?\;]) out+=$(printf '%%%02X' "'$c") ;;
      *) out+=$c ;;
    esac
  done
  print -n -- "$out"
}

__myterm_precmd() {
  local ec=$?
  if [[ -n ${__myterm_ran:-} ]]; then
    __myterm_emit $'\e]133;D;'"$ec"$'\a'
    unset __myterm_ran
  fi
  __myterm_emit $'\e]133;A\a'
  local path
  path=$(__myterm_encode "$PWD")
  __myterm_emit $'\e]7;file://'"${HOST:-localhost}""$path"$'\a'
}

__myterm_preexec() {
  local cmd=$1
  cmd=${cmd//$'\e'/}
  cmd=${cmd//$'\a'/}
  typeset -g __myterm_ran=1
  __myterm_emit $'\e]133;C;'"$cmd"$'\a'
}

__myterm_line_init() {
  __myterm_emit $'\e]133;B\a'
  if (( $+functions[__myterm_saved_line_init] )); then
    __myterm_saved_line_init "$@"
  fi
}

precmd_functions=(__myterm_precmd ${precmd_functions:#__myterm_precmd})
preexec_functions=(__myterm_preexec ${preexec_functions:#__myterm_preexec})

if (( $+functions[zle-line-init] )); then
  functions[__myterm_saved_line_init]=$functions[zle-line-init]
fi
function zle-line-init {
  __myterm_line_init "$@"
}
zle -N zle-line-init
