//! verdict: javac 25.0.5 reject h=e12eec32011d4477 compiler.err.pattern.dominated@4:68 compiler.err.unconditional.pattern.and.default@4:80
//! varies: the unconditional pattern also dominates a later label
interface Animal {} interface Dog extends Animal {}
class T { void f(Animal a) { switch (a) { case Animal x -> {} case Dog d -> {} default -> {} } } }
                                                                // ^^^^^ J22003 supertype-pattern-first
                                                                            // ^^^^^^^ J22007 default-after-unconditional-pattern
