//! verdict: javac 27.0.1.1 reject h=9d07f1dc46838af0 compiler.err.invalid.supertype.record@4:9 compiler.err.enum.no.subclassing@6:9
class Use {
    void body() {
        class LocalRecord extends java.lang.Record {}
        //~^ J14021 local-explicit-record-superclass
        class LocalEnum extends java.lang.Enum<LocalEnum> {}
        //~^ J14021 local-explicit-enum-superclass
    }
}
