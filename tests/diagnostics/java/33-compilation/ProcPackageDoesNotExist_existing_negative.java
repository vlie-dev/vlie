//! release: 25
//! tests: J33046 package-name-operand-that-names-a-package
//! options: -processor p.Any -proc:only -XDprocess.packages java.util
//! expect: none
//! verdict: javac 25.0.5 accept h=caf6274b635c9110
// ===== file: classpath/procs/p/Any.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedSourceVersion(SourceVersion.RELEASE_25)
@SupportedAnnotationTypes("*")
public class Any extends AbstractProcessor {
    public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {
        return false;
    }
}
// ===== file: Use.java =====
class Use {
}
