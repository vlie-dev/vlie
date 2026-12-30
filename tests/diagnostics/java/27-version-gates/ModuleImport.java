//! release: 24
//! verdict: javac 27.0.1.1 reject h=63576c820130fb2c compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.module.imports,-)@3:8
import module java.base;
//~^ J27009 module-import-below-release-25
class T {}
