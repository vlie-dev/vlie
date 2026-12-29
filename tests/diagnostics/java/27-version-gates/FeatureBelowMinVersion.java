//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 reject h=291b101a45a9228e compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.private.intf.methods,-)@7:23 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.var.in.try.with.resources,-)@13:20 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.multiple.case.labels,-)@21:21 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.switch.rules,-)@31:20
import java.io.StringReader;

interface Helper {
    private int secret() { return 1; }
//  ^^^^^^^^^^^^^^^^^^ J27014 private-interface-method-below-release-9
}

class Gates {
    void resource(StringReader reader) throws Exception {
        try (reader) {
//           ^^^^^^ J27014 variable-as-try-resource-below-release-9
            reader.read();
        }
    }

    void labels(int x) {
        switch (x) {
            case 1, 2:
//                  ^ J27014 several-case-labels-below-release-14
                break;
            default:
                break;
        }
    }

    void rules(int x) {
        switch (x) {
            case 1 -> System.out.println(x);
//                 ^^ J27014 switch-rule-statement-below-release-14
            default -> System.out.println(0);
        }
    }
}
