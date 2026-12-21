//! verdict: javac 25.0.5 reject h=e94df73e1d01a032 compiler.err.already.defined(-,kindname.constructor)@7:5
// Two constructors with the same parameter types are one signature declared
// twice (JLS 8.8.2).
class Gadget {
    Gadget(int size) {}

    Gadget(int count) {}
//  ^ J05007 duplicate-constructor
}
