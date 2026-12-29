//! tests: J06007 var-names-no-type-below-release-10
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 reject h=3f6bbeb281c8ba04 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@11:9 compiler.warn.restricted.type.not.allowed@11:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@14:14 compiler.warn.restricted.type.not.allowed@14:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@17:14 compiler.warn.restricted.type.not.allowed@17:18 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@20:14 compiler.warn.restricted.type.not.allowed@20:18
import java.io.InputStream;
import java.io.InputStreamReader;
import java.util.List;

class Locals {
    void f(List<String> names, InputStream in) throws Exception {
        var count = 1;
        //~^ J06007 var-names-no-type-below-release-10
        //~^^ J27015 restricted-name-as-a-type
        for (var name : names) {}
        //~^ J06007 var-names-no-type-below-release-10
        //~^^ J27015 restricted-name-as-a-type
        for (var i = 0; i < 2; i++) {}
        //~^ J06007 var-names-no-type-below-release-10
        //~^^ J27015 restricted-name-as-a-type
        try (var reader = new InputStreamReader(in)) {}
        //~^ J06007 var-names-no-type-below-release-10
        //~^^ J27015 restricted-name-as-a-type
    }
}
