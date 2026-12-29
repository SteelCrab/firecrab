// Run the key operation in a subshell so its traps, arguments and umask stay private.
concat!(
    "migrate_github() (\nanswer=\"ready $1\"\nset -- migrate ''\n",
    include_str!("../keys/github.sh"),
    "\n)\n",
    include_str!("account.sh")
)
