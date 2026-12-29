//! tests: J15028 local-kinds
//! verdict: javac 27.0.1.1 reject h=a83a0820437ee83f compiler.err.attribute.value.must.be.constant@20:12 compiler.err.attribute.value.must.be.constant@23:16 compiler.err.attribute.value.must.be.constant@27:16 compiler.err.attribute.value.must.be.constant@33:20 compiler.err.attribute.value.must.be.constant@38:16
@interface A {
    int value();
}

interface Task {
    void run();
}

interface IntTask {
    void apply(int k);
}

record P(int x) {}

class Bindings {
    void m(P o, int[] ns) {
        var i = 2;
        @A(i) int a;
//         ^ J15028 local-kinds
        for (var n : ns) {
            @A(n) int b;
//             ^ J15028 local-kinds
        }
        if (o instanceof P(int x)) {
            @A(x) int c;
//             ^ J15028 local-kinds
        }
        Task r = new Task() {
            public void run() {}
            void q(int p) {
                @A(p) int d;
//                 ^ J15028 local-kinds
            }
        };
        IntTask f = (int k) -> {
            @A(k) int e;
//             ^ J15028 local-kinds
        };
    }
}
