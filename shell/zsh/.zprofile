__myterm_user=${MYTERM_USER_ZDOTDIR:-$HOME}
if [[ -f $__myterm_user/.zprofile ]]; then
  source $__myterm_user/.zprofile
fi
unset __myterm_user
