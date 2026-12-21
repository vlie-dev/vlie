//! tests: J21007 switch-local-assigned-in-unreached-case
//! expect: none
//! verdict: javac 25.0.5 accept h=2acafc0334001076
class SwitchLocalAssignedInUnreachedCase {
    void run(int k) {
        switch (k) {
            case 1:
                int x = 1;
                break;
            case 2:
                x = 2;
                Runnable r = () -> System.out.println(x);
                r.run();
        }
    }
}
