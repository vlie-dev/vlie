//! verdict: javac 27.0.1.1 reject h=ac005ab5ea970657 compiler.err.name.clash.same.erasure.no.override@9:14 compiler.err.name.clash.same.erasure.no.hide@11:21
class Box<X> {
    static class Base {
        void put(Box<String> box) { }
        static void make(Box<String> box) { }
    }

    static class Child extends Base {
        void put(Box<Integer> box) { }
//~^ J13023 instance-method-same-erasure-no-override
        static void make(Box<Integer> box) { }
//~^ J13030 static-method-same-erasure-no-hide
    }
}
