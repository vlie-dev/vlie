class Made : Sizer by (Sizer { 1 }) { }

class Wrapped : Sizer by wrap(Sizer { 1 }) { }

val made = object : Sizer by (Sizer { 1 }) { }
