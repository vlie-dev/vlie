val <out T> List<T>.firstOrTodo: T
  // ^^^ K09004
    get() = TODO()
