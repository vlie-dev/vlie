//! tests: J22003 guarded-earlier-pattern
//! expect: none
//! verdict: javac 25.0.5 accept h=ba272da18ebcded9
class T { void f(Object o) { switch (o) { case CharSequence c when c.length() > 1 -> {} case String s -> {} default -> {} } } }
