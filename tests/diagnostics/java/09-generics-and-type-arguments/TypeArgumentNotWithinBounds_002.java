//! verdict: javac 27.0.1.1 reject h=ef999d950169cd53 compiler.err.not.within.bounds@6:35
interface Face {}
class Impl implements Face {}
class NotFace {}
class Holder<T extends Face> {}
class C { Holder<Impl> ok; Holder<NotFace> bad; }
                               // ^^^^^^^ J09003 interface-bound
