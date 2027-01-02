//! tests: J09006 nonreifiable-enclosing-type
//! tests: J09006 inherited-enclosing-type
//! verdict: javac 27.0.1.1 reject h=c254d7b919f25573 compiler.err.generic.array.creation@7:18 compiler.err.generic.array.creation@10:24
class Outer<T> { class Member {} }
class Fixed extends Outer<String> {}
class Use {
    Object bad = new Outer<String>.Member[] {};
//~^ J09006 nonreifiable-enclosing-type
    Object good = new Outer<?>.Member[] {};
    Object inherited = new Fixed.Member[] {};
//~^ J09006 inherited-enclosing-type
}
