//! tests: J33037 package-private-processor
//! options: -proc:full -processor p.Hidden
//! compilation: J33037
//! verdict: javac 27.0.1.1 reject h=8d112c3e60b519c7 compiler.err.proc.processor.cant.instantiate@0:0
// ===== file: classpath/procs/p/Hidden.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedAnnotationTypes("*")
class Hidden extends AbstractProcessor {
    public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {
        return false;
    }

    public SourceVersion getSupportedSourceVersion() {
        return SourceVersion.latest();
    }
}
// ===== file: Use.java =====
class Use {
}
