__grammi_user=${GRAMMI_USER_ZDOTDIR:-$HOME}
if [[ -f $__grammi_user/.zprofile ]]; then
  source $__grammi_user/.zprofile
fi
unset __grammi_user
