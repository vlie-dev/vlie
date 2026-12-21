//! verdict: javac 25.0.5 reject h=4000909d292f3087 compiler.err.annotation.missing.default.value@3:1
@interface Pair { int a(); int b() default 0; }
@Pair(b = 2) class C {}
//~^ J15003 only-defaulted-element-supplied
