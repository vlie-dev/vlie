//! tests: J33039 supported-source-version-below-the-source-level
//! options: -proc:only -processor p.Old
//! compilation: J33039
//! verdict: javac 27.0.1.1 accept h=ed4ceffc83f1b354 compiler.warn.proc.processor.incompatible.source.version@0:0
// ===== file: classpath/procs/p/Old.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedSourceVersion(SourceVersion.RELEASE_6)
@SupportedAnnotationTypes("*")
public class Old extends AbstractProcessor {
    public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {
        return true;
    }
}
// ===== file: Use.java =====
class Use {
}
