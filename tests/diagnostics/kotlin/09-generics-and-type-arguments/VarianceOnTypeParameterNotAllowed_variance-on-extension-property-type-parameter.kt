//! verdict: kotlinc 2.4.20 reject h=f14c8812cfd4e9b6 VARIANCE_ON_TYPE_PARAMETER_NOT_ALLOWED@3:6
//! tests: K09004 variance-on-extension-property-type-parameter
val <out T> List<T>.firstOrTodo: T
  // ^^^ K09004
    get() = TODO()
