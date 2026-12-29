//! verdict: javac 27.0.1.1 reject h=d4a7d5272e214193 compiler.err.cant.resolve.args(-,kindname.method)@16:17
class Outer<T> {
    class Inner {
        int count = 1;

        void bump() {}
    }
}

class Use {
    void make(Outer<String> outer) {
        Outer<String>.Inner a = outer.new Inner() {
            void run() {
                bump();
                count += 1;
                missing();
//              ^ J06005 qualified-anonymous-class-member-it-does-not-inherit
            }
        };
    }
}
