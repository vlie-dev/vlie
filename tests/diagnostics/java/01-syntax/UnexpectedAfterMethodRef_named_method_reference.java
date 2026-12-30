//! tests: J01034 named-method-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=008efbc2a8a266e0
class Near { java.util.function.Supplier<String> f = "a"::toString; }
