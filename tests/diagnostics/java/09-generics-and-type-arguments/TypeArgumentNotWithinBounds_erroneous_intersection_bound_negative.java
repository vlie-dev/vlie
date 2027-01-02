//! tests: J09003 erroneous-intersection-bound-suppresses-bound-check
//! verdict: javac 27.0.1.1 reject h=d565883588002fb7 compiler.err.intf.expected.here@6:30
interface Marker {}
class Concrete {}

class Box<T extends Marker & Concrete> {} //~ J14009 class-as-additional-bound

class Use {
    Box<String> b = null;
}
