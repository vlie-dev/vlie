//! tests: J05005 case-label-redeclares-group-local
//! verdict: javac 27.0.1.1 reject h=be0665f9335156cb compiler.err.already.defined(-,kindname.variable)@11:25 compiler.err.already.defined(-,kindname.variable)@20:25 compiler.err.already.defined(-,kindname.variable)@22:23
// JLS 6.3, 6.4: a local declared in a switch group is in scope in the rest
// of the switch block, so a later case label's pattern variable may not take
// its name. A local inside a group's block, or declared after the label, is
// out of scope there.
class C {
    void oneLabel(Object o) {
        switch (o) {
            case Integer i: String s = ""; break;
            case String s: break;
//~^ J05005 case-label-redeclares-group-local
            default: break;
        }
    }

    void twoLabels(Object o) {
        switch (o) {
            case Integer i: String s = ""; break;
            case String s: break;
//~^ J05005 case-label-redeclares-group-local
            case Long s: break;
//~^ J05005 case-label-redeclares-group-local
            default: break;
        }
    }

    void localInBlock(Object o) {
        switch (o) {
            case Integer i: { String s = ""; break; }
            case String s: break;
            default: break;
        }
    }

    void localAfterLabel(Object o) {
        switch (o) {
            case String s: break;
            default: String s = ""; break;
        }
    }
}
