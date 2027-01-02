//! verdict: javac 27.0.1.1 reject h=268446c3acbce9cc compiler.err.duplicate.annotation.missing.container@4:6
@interface Repeatable {}
@Repeatable @interface One {}
@One @One class C {} //~ J15006 shadowed-repeatable
