//! tests: J21002 switch-local-assigned-after-fallthrough-in-loop
//! verdict: javac 27.0.1.1 reject h=d5d92a575abae17b compiler.err.var.might.already.be.assigned@11:21
class SwitchFinalAfterFallthroughInLoop {
    void run(int k) {
        while (true) {
            switch (k) {
                case 1:
                    final int x;
                    x = 1;
                case 2:
                    x = 2;
                    //~^ J21002 switch-local-assigned-after-fallthrough-in-loop
                    break;
            }
        }
    }
}
