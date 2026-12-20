# grammi reads the user's startup files from here. It never writes them.
# A nested source of this file (the user's own .zshenv starting zsh) bails out.
if [[ -n ${GRAMMI_INTEGRATION:-} ]]; then
  return 0
fi
typeset -g GRAMMI_INTEGRATION=1

__grammi_user=${GRAMMI_USER_ZDOTDIR:-$HOME}
if [[ -f $__grammi_user/.zshenv ]]; then
  source $__grammi_user/.zshenv
fi
unset __grammi_user

# `zsh -c` reads only this file. Hand ZDOTDIR back so the script sees the user's.
if [[ ! -o interactive ]]; then
  if [[ -n ${GRAMMI_USER_ZDOTDIR+x} ]]; then
    ZDOTDIR=$GRAMMI_USER_ZDOTDIR
  else
    unset ZDOTDIR
  fi
fi
