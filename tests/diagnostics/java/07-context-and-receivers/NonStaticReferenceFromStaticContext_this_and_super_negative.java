//! tests: J07001 instance-receivers
//! expect: none
//! verdict: javac 27.0.1.1 accept h=11e06b0ddb38b7e3
interface I {
    default Object self() { return this; }
}

class Base {
    int f;
    void m() {}
}

class Outer extends Base implements I {
    static Base instance = new Base() {
        int n = this.f + super.f;
        { m(); }
    };
    static {
        class InBlock extends Base {
            int n = this.f + super.f;
            void call() { m(); }
        }
    }
    Object a = this;
    int b = super.f;
    { this.m(); super.m(); }
    Outer() { this.m(); super.m(); }
    Object selfFromI() { return I.super.self(); }

    class Inner {
        Object outer = Outer.this;
        int n = Outer.super.f;
        void call() { Outer.super.m(); }
    }

    static class Nested extends Base {
        int read() { return this.f + super.f; }
    }

    static void run() {
        class Local extends Base {
            class Member {
                int read() { return Local.this.f + f; }
            }
            Object a = this;
            int b = super.f;
            { this.m(); super.m(); }
            Local() { this.m(); super.m(); }
            void call() { this.m(); super.m(); m(); }
        }
        Object obj = new Base() {
            Object a = this;
            int b = super.f;
            { this.m(); super.m(); }
            void call() { this.m(); super.m(); m(); }
        };
    }
}
