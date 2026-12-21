//! verdict: javac 25.0.5 reject h=8e54c60a87ccf202 compiler.err.pattern.dominated@3:64 compiler.err.unconditional.pattern.and.default@3:80
class Base {} class Derived extends Base {}
class T { void g(Base b) { switch (b) { case Base x -> {} case Derived d -> {} default -> {} } } }
                                                            // ^^^^^^^^^ J22003 supertype-pattern-first
                                                                            // ^^^^^^^ J22007 default-after-unconditional-pattern
