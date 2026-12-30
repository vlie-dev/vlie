//! tests: J01026 closed-type-arguments-and-parameters
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2c0b8436ba70cf61
class Near<T> { java.util.List<T> a; }
