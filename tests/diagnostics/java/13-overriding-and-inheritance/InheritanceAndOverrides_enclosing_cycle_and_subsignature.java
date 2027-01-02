//! tests: J13003 type-bound-repeated-interface
//! tests: J13002 enum-record-and-local-different-arguments
//! tests: J13002 type-parameter-bound-different-arguments
//! tests: J13010 enum-record-and-local-unrelated-defaults
//! tests: J13012 same-erasure-non-subsignature-override
//! tests: J13019 local-interface-default-object-member
//! tests: J13016 receiver-parameter-and-trailing-array
//! xlint: overrides
//! verdict: javac 27.0.1.1 reject h=229ef224b8ef7cc6 compiler.err.repeated.interface@14:38 compiler.err.cant.inherit.diff.arg@20:28 compiler.err.cant.inherit.diff.arg@23:1 compiler.err.cant.inherit.diff.arg@26:1 compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@37:1 compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@40:1 compiler.err.method.does.not.override.superclass@48:5 compiler.err.name.clash.same.erasure.no.override@50:10 compiler.err.invalid.accessor.method.in.record(compiler.misc.accessor.method.must.not.be.static,-)@56:23 compiler.warn.override.equals.but.not.hashcode@60:1 compiler.err.cant.inherit.diff.arg@71:9 compiler.err.repeated.interface@71:56 compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@75:9 compiler.err.default.overrides.object.member@79:28
interface Mark {}
interface Tag<T> {}
class Box<T> {}

class RepeatedBound<T extends Mark & Mark> {}
//~^ J13003 type-bound-repeated-interface

interface LeftTag extends Tag<String> {}
interface RightTag extends Tag<Integer> {}

class ConflictingTypeBound<T extends LeftTag & RightTag> {}
//~^ J13002 type-parameter-bound-different-arguments

enum ConflictingEnum implements LeftTag, RightTag { ONE }
//~^ J13002 enum-record-and-local-different-arguments

record ConflictingRecord() implements LeftTag, RightTag {}
//~^ J13002 enum-record-and-local-different-arguments

interface DefaultLeft {
    default int id() { return 1; }
}

interface DefaultRight {
    default int id() { return 2; }
}

enum UnrelatedDefaultsEnum implements DefaultLeft, DefaultRight {}
//~^ J13010 enum-record-and-local-unrelated-defaults

record UnrelatedDefaultsRecord() implements DefaultLeft, DefaultRight {}
//~^ J13010 enum-record-and-local-unrelated-defaults

class OverrideBase {
    void take(Box<String> value) {}
}

class MismatchedOverride extends OverrideBase {
    @Override
    //~^ J13012 same-erasure-non-subsignature-override
    void take(Box<Integer> value) {}
    //~^ J13023
}

record StaticAccessorRecord(int x) {
    @Override
    public static int x() { return 0; }
    //~^ J14013
}

class ReceiverEqualsOnly {
//~^ J13016 receiver-parameter-and-trailing-array
    public boolean equals(ReceiverEqualsOnly this, Object other) { return false; }
}

class TrailingArrayEquals {
    public boolean equals(Object other[]) { return false; }
}

class LocalInheritanceHost {
    void run() {
        class LocalConflict implements Tag<String>, Tag<Integer> {}
        //~^ J13002 enum-record-and-local-different-arguments
        //~^^ J13003

        class LocalUnrelatedDefaults implements DefaultLeft, DefaultRight {}
        //~^ J13010 enum-record-and-local-unrelated-defaults

        interface LocalBadDefault {
            default String toString() { return ""; }
            //~^ J13019 local-interface-default-object-member
        }
    }
}
