//! verdict: javac 27.0.1.1 reject h=f06626fb314528e8 compiler.err.expected@2:31
class Foo { void bar() { foo() } void foo() {} }
//                            ^ J01001 expression-statement
