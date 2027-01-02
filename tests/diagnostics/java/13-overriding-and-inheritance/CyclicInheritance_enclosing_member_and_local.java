//! tests: J13001 enclosing-member-and-local-cycle
//! verdict: javac 27.0.1.1 reject h=7d1c10e4da949b3b compiler.err.cyclic.inheritance@3:1 compiler.err.cyclic.inheritance@12:1 compiler.err.cyclic.inheritance@27:9 compiler.err.cyclic.inheritance@36:1
class EnclosingCycle extends EnclosingCycle.Inner {
//~^ J13001 enclosing-member-and-local-cycle
    static class Inner {}
}

class MutualEnclosingA extends MutualEnclosingB.Inner {
    static class Inner {}
}

class MutualEnclosingB extends MutualEnclosingA.Inner {
//~^ J13001 enclosing-member-and-local-cycle
    static class Inner {}
}

class LegalOuter extends LegalBase {
    static class Inner {}
}

class LegalBase {
    static class Sub extends LegalOuter.Inner {}
}

class LocalCycleHost {
    void run() {
        class LocalSelf extends LocalSelf {}
        //~^ J13001 enclosing-member-and-local-cycle
    }
}

interface MixedCycleA extends MixedCycleC.Inner, MixedCycleB {
    interface Inner {}
}

interface MixedCycleB extends MixedCycleA.Inner, MixedCycleC {
//~^ J13001 enclosing-member-and-local-cycle
    interface Inner {}
}

interface MixedCycleC extends MixedCycleB.Inner, MixedCycleA {
    interface Inner {}
}
