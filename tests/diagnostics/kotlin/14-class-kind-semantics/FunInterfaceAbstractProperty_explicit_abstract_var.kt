fun interface Task {
    fun run()
    abstract var count: Int
              // ^^^^^ K14015 explicit-abstract-var
}
