//! verdict: javac 25.0.5 reject h=b98df3617ac4b2e7 compiler.err.name.clash.same.erasure.no.override@9:14 compiler.err.name.clash.same.erasure.no.hide@11:21
class Box<X> {
    static class Base {
        void put(Box<String> box) { }
        static void make(Box<String> box) { }
    }

    static class Child extends Base {
        void put(Box<Integer> box) { }
//~^ J13023 instance-method-same-erasure-no-override
        static void make(Box<Integer> box) { }
//~^ J13023 static-method-same-erasure-no-hide
    }
}
