//! verdict: javac 27.0.1.1 reject h=d8699f1712c0af23 compiler.err.not.within.bounds@6:28
class Bound {}
class Sub extends Bound {}
class Unrel {}
class Box<T extends Bound> {}
class C { Box<Sub> ok; Box<Unrel> bad; }
                        // ^^^^^ J09003 class-bound
