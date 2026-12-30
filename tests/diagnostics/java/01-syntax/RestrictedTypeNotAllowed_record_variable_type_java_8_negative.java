//! release: 8
//! compilation: J33005 J33006 J33007
//! tests: J01087 record-as-a-variable-type-below-release-16
//! verdict: javac 27.0.1.1 reject h=660af719566ff3df compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.records,-)@8:5 compiler.warn.restricted.type.not.allowed.preview@8:5 compiler.warn.restricted.type.not.allowed.preview@9:11 compiler.warn.restricted.type.not.allowed.preview@10:17 compiler.warn.restricted.type.not.allowed.preview@13:16 compiler.warn.restricted.type.not.allowed.preview@14:16 compiler.warn.restricted.type.not.allowed.preview@15:22 compiler.warn.restricted.type.not.allowed.preview@16:16 compiler.warn.restricted.type.not.allowed.preview@17:21 compiler.warn.restricted.type.not.allowed.preview@24:7
// The compilers of Java 8 and 11 accept this file. javac 25 reads the same
// declarations at those releases, and reports the first as a record feature.
class Records {
    record first; //~ J27016
    final record second = null, third = null; //~ J27016
    @Deprecated record grid[]; //~ J27016

    void locals() {
        record plain; //~ J27016
        record made = new record(), other = null; //~ J27016
        final record fixed = made; //~ J27016
        record cells[] = new record[1]; //~ J27016
        for (record each : cells) { //~ J27016
            plain = each;
        }
        plain = made;
    }
}

class record {} //~ J27016
