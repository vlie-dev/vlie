//! tests: J09008 inherited-raw-outer
//! verdict: javac 27.0.1.1 reject h=f2b135a3cf2a6222 compiler.err.improperly.formed.type.inner.raw.param@7:15
class Outer<T> { class Member<U> {} }
class Raw extends Outer {}
class Fixed extends Outer<String> {}
class Use {
    Raw.Member<Use> bad;
//~^ J09008 inherited-raw-outer
    Fixed.Member raw;
    Fixed.Member<Use> good;
}
