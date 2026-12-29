//! tests: J01034 named-method-reference
//! expect: none
//! verdict: javac 25.0.5 accept h=008efbc2a8a266e0
class Near { java.util.function.Supplier<String> f = "a"::toString; }
