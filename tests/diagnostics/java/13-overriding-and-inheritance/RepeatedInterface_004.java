//! verdict: javac 27.0.1.1 reject h=cbd9d49274c31bbf compiler.err.repeated.interface@2:39
class R implements Runnable, java.lang.Runnable { public void run() {} }
//                           ^^^^^^^^^^^^^^^^^^ J13003 same-interface-written-two-ways
