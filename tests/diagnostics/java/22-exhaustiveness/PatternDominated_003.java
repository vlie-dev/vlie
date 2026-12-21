//! verdict: javac 25.0.5 reject h=a418b08016409728 compiler.err.pattern.dominated@3:66
interface Shape {} interface Round extends Shape {} interface Circle extends Round {}
class T { void h(Shape s) { switch (s) { case Round r -> {} case Circle c -> {} default -> {} } } }
                                                              // ^^^^^^^^ J22003 supertype-pattern-first
