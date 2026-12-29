//! tests: J01062 bounded-wildcard
//! expect: none
//! verdict: javac 25.0.5 accept h=c531559212466f1f
class Near { java.util.List<? extends Number> a; }
