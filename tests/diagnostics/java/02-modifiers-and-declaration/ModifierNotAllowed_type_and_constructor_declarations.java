//! tests: J02010 type-and-constructor-declarations
//! tests: J02009 type-declaration-combinations
//! verdict: javac 27.0.1.1 reject h=174d6397efea5dd0 compiler.err.mod.not.allowed.here@4:9 compiler.err.illegal.combination.of.modifiers@7:16 compiler.err.mod.not.allowed.here@11:15 compiler.err.mod.not.allowed.here@14:18 compiler.err.mod.not.allowed.here@17:11 compiler.err.mod.not.allowed.here@20:14 compiler.err.mod.not.allowed.here@23:12 compiler.err.mod.not.allowed.here@26:11 compiler.err.illegal.combination.of.modifiers@30:24 compiler.err.illegal.combination.of.modifiers@34:20
private class TopPrivate {}
//~^ J02010 type-and-constructor-declarations

abstract final class AbstractFinal {}
//~^ J02009 type-declaration-combinations

class Holder {
    transient class TransientMember {}
//~^ J02010 type-and-constructor-declarations

    synchronized interface SyncInterface {}
//~^ J02010 type-and-constructor-declarations

    final enum FinalEnum { A }
//~^ J02010 type-and-constructor-declarations

    abstract record AbstractRecord(int x) {}
//~^ J02010 type-and-constructor-declarations

    static Holder() {}
//~^ J02010 type-and-constructor-declarations

    final Holder(int x) {}
//~^ J02010 type-and-constructor-declarations

    void local() {
        abstract final class LocalBoth {}
//~^ J02009 type-declaration-combinations
    }

    private public class Both {}
//~^ J02009 type-declaration-combinations
}
