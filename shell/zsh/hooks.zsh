# OSC 133 (prompt, command, exit) and OSC 7 (folder). Prepended, not appended:
# add-zsh-hook would run us last, after other precmd hooks had already replaced $?.
if [[ -n ${__grammi_hooks:-} ]]; then
  return 0
fi
typeset -g __grammi_hooks=1

__grammi_emit() {
  print -n -- "$1"
}

# Percent-encode bytes that would break the OSC 7 URL. UTF-8 is left as-is.
__grammi_encode() {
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

__grammi_precmd() {
  local ec=$?
  if [[ -n ${__grammi_ran:-} ]]; then
    __grammi_emit $'\e]133;D;'"$ec"$'\a'
    unset __grammi_ran
  fi
  __grammi_emit $'\e]133;A\a'
  local path
  path=$(__grammi_encode "$PWD")
  __grammi_emit $'\e]7;file://'"${HOST:-localhost}""$path"$'\a'
}

__grammi_preexec() {
  local cmd=$1
  cmd=${cmd//$'\e'/}
  cmd=${cmd//$'\a'/}
  typeset -g __grammi_ran=1
  __grammi_emit $'\e]133;C;'"$cmd"$'\a'
}

__grammi_line_init() {
  __grammi_emit $'\e]133;B\a'
  if (( $+functions[__grammi_saved_line_init] )); then
    __grammi_saved_line_init "$@"
  fi
}

precmd_functions=(__grammi_precmd ${precmd_functions:#__grammi_precmd})
preexec_functions=(__grammi_preexec ${preexec_functions:#__grammi_preexec})

if (( $+functions[zle-line-init] )); then
  functions[__grammi_saved_line_init]=$functions[zle-line-init]
fi
function zle-line-init {
  __grammi_line_init "$@"
}
zle -N zle-line-init
