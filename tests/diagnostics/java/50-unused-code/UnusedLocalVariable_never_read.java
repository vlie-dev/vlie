//! enable: J50002
//! verdict: javac 27.0.1.1 accept h=3526a38863a3b15c
// A local nothing reads, whether it has an initializer, assignments or
// neither, and a lambda's own local.
class UnusedLocalVariable_never_read {
    void f(int input) {
        int count = input;
        //  ^ J50002 local-never-read
        String label;
        //     ^ J50002 local-never-read
        label = "x";
        Runnable r = () -> {
            int inner = 2;
            //  ^ J50002 local-never-read
        };
        r.run();
    }
}
