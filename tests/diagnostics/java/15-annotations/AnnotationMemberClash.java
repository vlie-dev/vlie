//! verdict: javac 27.0.1.1 reject h=527ddbd875132749 compiler.err.intf.annotation.member.clash@3:9 compiler.err.intf.annotation.member.clash@5:12
@interface Clashing {
    int hashCode();
//      ^ J15015 element-named-hash-code
    String toString();
//         ^ J15015 element-named-to-string
}
