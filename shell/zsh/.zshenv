# myterm reads the user's startup files from here. It never writes them.
# A nested source of this file (the user's own .zshenv starting zsh) bails out.
if [[ -n ${MYTERM_INTEGRATION:-} ]]; then
  return 0
fi
typeset -g MYTERM_INTEGRATION=1

__myterm_user=${MYTERM_USER_ZDOTDIR:-$HOME}
if [[ -f $__myterm_user/.zshenv ]]; then
  source $__myterm_user/.zshenv
fi
unset __myterm_user

# `zsh -c` reads only this file. Hand ZDOTDIR back so the script sees the user's.
if [[ ! -o interactive ]]; then
  if [[ -n ${MYTERM_USER_ZDOTDIR+x} ]]; then
    ZDOTDIR=$MYTERM_USER_ZDOTDIR
  else
    unset ZDOTDIR
  fi
fi
