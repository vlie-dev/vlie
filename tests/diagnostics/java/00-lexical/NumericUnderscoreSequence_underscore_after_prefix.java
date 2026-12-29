//! verdict: javac 25.0.5 reject h=c27cedfb5747396c compiler.err.illegal.underscore@2:21
class A { int x = 0x_1; }
//                ^^^^ J00014 underscore-after-prefix
