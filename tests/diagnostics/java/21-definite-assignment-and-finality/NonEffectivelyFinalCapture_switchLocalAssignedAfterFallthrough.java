//! tests: J21007 switch-local-assigned-after-fallthrough
//! verdict: javac 27.0.1.1 reject h=9bc4175a7d2ba003 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.lambda,-)@10:55
class SwitchLocalAssignedAfterFallthrough {
    void run(int k) {
        switch (k) {
            case 1:
                int x = 1;
            case 2:
                x = 2;
                Runnable r = () -> System.out.println(x);
                //~^ J21007 switch-local-assigned-after-fallthrough
                r.run();
        }
    }
}
