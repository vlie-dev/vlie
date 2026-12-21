//! tests: J07002 interface-member-class
//! expect: none
//! verdict: javac 25.0.5 accept h=65d737df3e8d010a
interface Marker { class Factory { static Marker create() { return new Impl(); } } final class Impl implements Marker {} }
