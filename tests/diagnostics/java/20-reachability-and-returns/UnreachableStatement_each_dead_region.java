//! verdict: javac 27.0.1.1 reject h=bf47ce5ccdf203c9 compiler.err.unreachable.stmt@9:13 compiler.err.unreachable.stmt@15:13 compiler.err.unreachable.stmt@18:13 compiler.err.unreachable.stmt@21:23 compiler.err.unreachable.stmt@25:13 compiler.err.unreachable.stmt@30:17 compiler.err.unreachable.stmt@33:13 compiler.err.unreachable.stmt@37:9 compiler.err.unreachable.stmt@39:9
// javac reports each statement its liveness finds dead and takes the code
// after it as reachable again: two regions of one body, a jump inside a dead
// region, an empty statement that revives nothing, and a loop never entered.
class UnreachableStatement_each_dead_region {
    void f(boolean a, boolean b, int n) {
        if (a) {
            return;
            n++;
         // ^ J20001 each-dead-region
            n--;
        }
        if (b) {
            return;
            n++;
         // ^ J20001
            return;
            n--;
         // ^ J20001
        }
        while (false) {
                   // ^ J20001
            n++;
            return;
            n--;
         // ^ J20001
        }
        Runnable r = () -> {
            return;
            int m = 1;
             // ^ J20001
            return;
            m++;
         // ^ J20001
        };
        return;
        ;
     // ^ J20001
        n++;
     // ^ J20001
    }
}
