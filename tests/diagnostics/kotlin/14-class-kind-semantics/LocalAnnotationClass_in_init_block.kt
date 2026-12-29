class Host {
    init {
        annotation class Local
                      // ^^^^^ K14019 in-init-block
    }
}
