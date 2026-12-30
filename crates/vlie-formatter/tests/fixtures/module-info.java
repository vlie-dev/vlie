@A
@Deprecated(forRemoval=true)
open module m{requires java.base;requires   transitive a.b;
exports a.b to c,d;uses x.Y;

provides x.Y with z.W,z.V;}
