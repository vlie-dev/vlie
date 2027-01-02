//! tests: J15011 cross-interface-generic-sam-incompatible-parameter-types
//! verdict: javac 27.0.1.1 reject h=972484399a563a5a compiler.err.bad.functional.intf.anno.1(compiler.misc.not.a.functional.intf.1,-)@9:1 compiler.err.name.clash.same.erasure.no.override@11:10
import java.util.List;

interface I1 {
    void accept(List<String> xs);
}

@FunctionalInterface //~ J15011 cross-interface-generic-sam-incompatible-parameter-types
interface NotSam extends I1 {
    void accept(List<Integer> xs); //~ J13023 instance-method-same-erasure-no-override
}
