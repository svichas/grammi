# Restore ZDOTDIR before the user's rc. oh-my-zsh and similar read it, and would
# otherwise look inside this temporary directory and stall.
if [[ -n ${MYTERM_USER_ZDOTDIR+x} ]]; then
  ZDOTDIR=$MYTERM_USER_ZDOTDIR
else
  unset ZDOTDIR
fi

__myterm_user=${ZDOTDIR:-$HOME}
if [[ -f $__myterm_user/.zshrc ]]; then
  source $__myterm_user/.zshrc
fi
unset __myterm_user

# .zlogin is then the user's. Hooks stay, sourced by the path we were given.
if [[ -n ${MYTERM_HOOKS:-} && -f $MYTERM_HOOKS ]]; then
  source "$MYTERM_HOOKS"
fi
