//! tests: J33039 overridden-source-version-is-not-read-from-the-annotation
//! options: -proc:only -processor p.Overriding
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ec2b6d75c264a5be
// ===== file: classpath/procs/p/Overriding.java =====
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
public class Overriding extends AbstractProcessor {
    public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {
        return true;
    }

    @Override
    public SourceVersion getSupportedSourceVersion() {
        return SourceVersion.latest();
    }
}
// ===== file: Use.java =====
class Use {
}
