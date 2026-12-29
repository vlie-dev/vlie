//! tests: J01017 named-lambda-parameters
//! expect: none
//! verdict: javac 25.0.5 accept h=9b5890eda8bc44ac
class Near { java.util.function.IntBinaryOperator f = (a, b) -> a + b; }
