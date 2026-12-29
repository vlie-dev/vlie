//! verdict: javac 27.0.1.1 reject h=d2dee5a132e5d69a compiler.err.annotation.missing.default.value.1@3:1
@interface Pair { String a(); String b(); int c() default 1; }
@Pair
//~^ J15003 several-required-missing
class Holder {}
