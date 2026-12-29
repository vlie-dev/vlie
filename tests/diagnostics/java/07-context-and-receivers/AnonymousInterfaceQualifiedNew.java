//! verdict: javac 27.0.1.1 reject h=98adfd9f430c9619 compiler.err.anon.class.impl.intf.no.qual.for.new@5:23
class Outer {
    interface Listener {}
    Outer other;
    Object listener = other.new Listener() {};
//~^ J07008 anonymous-class-of-member-interface
}
