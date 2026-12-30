//! tests: J13004 qualified-nested-return-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=dc3c869171bbe33c
interface MethodDelegationBinder { class Record {} Record compile(int x); } class TargetMethodAnnotationDrivenBinder implements MethodDelegationBinder { public MethodDelegationBinder.Record compile(int x) { return null; } }
