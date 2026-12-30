//! tests: K09017 function-supertype
abstract class Funk<T> : (Funk<List<T>>) -> Unit //~ K09017
