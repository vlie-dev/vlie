//! tests: J33037 public-processor-with-a-default-constructor
//! options: -proc:full -processor p.Visible
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a0fa799d7a5a771d
// ===== file: classpath/procs/p/Visible.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedAnnotationTypes("*")
public class Visible extends AbstractProcessor {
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
