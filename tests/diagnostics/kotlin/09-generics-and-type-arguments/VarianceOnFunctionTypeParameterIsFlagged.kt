fun <out T> pick(x: T): T = x
  // ^^^ K09004

fun <in T> consume(x: T) {}
  // ^^ K09004
