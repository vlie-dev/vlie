# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# What Lombok 1.18 gives a Java class, as javac with Lombok on the processor
# path writes it into the class file and checks the code that uses it
# (SPC-0331, ADR-0686, ADR-0687). The rules come from Lombok's documented
# behavior and from class files javac 25 wrote, not from Lombok's source.

_L = "lombok."
_X = "lombok.experimental."

_GETTER = _L + "Getter"
_SETTER = _L + "Setter"
_WITH = _L + "With"
_WITH_X = _X + "Wither"
_VALUE = _L + "Value"
_DATA = _L + "Data"
_BUILDER = _L + "Builder"
_BUILDER_DEFAULT = _L + "Builder.Default"
_SINGULAR = _L + "Singular"
_NO_ARGS = _L + "NoArgsConstructor"
_ALL_ARGS = _L + "AllArgsConstructor"
_REQUIRED_ARGS = _L + "RequiredArgsConstructor"
_NON_NULL = _L + "NonNull"
_TO_STRING = _L + "ToString"
_EQUALS = _L + "EqualsAndHashCode"
_SNEAKY = _L + "SneakyThrows"
_SYNCHRONIZED = _L + "Synchronized"
_LOCKED = _L + "Locked"
_LOCKED_READ = _L + "Locked.Read"
_LOCKED_WRITE = _L + "Locked.Write"
_CUSTOM_LOG = _L + "CustomLog"
_NON_FINAL = _X + "NonFinal"
_PACKAGE_PRIVATE = _X + "PackagePrivate"
_ACCESSORS = _X + "Accessors"
_SUPER_BUILDER = _X + "SuperBuilder"
_FIELD_DEFAULTS = _X + "FieldDefaults"
_UTILITY = _X + "UtilityClass"
_FIELD_NAME_CONSTANTS = _X + "FieldNameConstants"
_STANDARD_EXCEPTION = _X + "StandardException"
_TOLERATE = _X + "Tolerate"
_DELEGATE = _X + "Delegate"
_DELEGATE_OLD = _L + "Delegate"
_EXTENSION_METHOD = _X + "ExtensionMethod"
_JACKSONIZED = "lombok.extern.jackson.Jacksonized"
_HELPER = _X + "Helper"
_WITH_BY = _X + "WithBy"
_CLEANUP = _L + "Cleanup"
_VAL = _L + "val"
_VAR = _L + "var"
_VAR_X = _X + "var"

# The logger annotations and the logger type each one's field has.
_LOGGERS = {
    "lombok.extern.java.Log": "java.util.logging.Logger",
    "lombok.extern.slf4j.Slf4j": "org.slf4j.Logger",
    "lombok.extern.slf4j.XSlf4j": "org.slf4j.ext.XLogger",
    "lombok.extern.log4j.Log4j": "org.apache.log4j.Logger",
    "lombok.extern.log4j.Log4j2": "org.apache.logging.log4j.Logger",
    "lombok.extern.apachecommons.CommonsLog": "org.apache.commons.logging.Log",
    "lombok.extern.jbosslog.JBossLog": "org.jboss.logging.Logger",
    "lombok.extern.flogger.Flogger": "com.google.common.flogger.FluentLogger",
}

_ACCESS = {
    "PUBLIC": "public",
    "PROTECTED": "protected",
    "PACKAGE": "package",
    "MODULE": "package",
    "PRIVATE": "private",
}

_OBJECT = class_type("java.lang.Object")
_STRING = class_type("java.lang.String")

# ── Annotations and values ──────────────────────────────────────────────────

def _find(annotations, name):
    for a in annotations:
        if a.qualified_name == name:
            return a
    return None

def _find_any(annotations, names):
    for name in names:
        a = _find(annotations, name)
        if a != None:
            return a
    return None

def _value(annotation, key, default):
    if annotation == None:
        return default
    v = annotation.values.get(key)
    if v == None:
        return default
    return v

def _list(annotation, key):
    # An element written as one value or as `{...}`, as a list.
    v = _value(annotation, key, None)
    if v == None:
        return []
    if type(v) == "list":
        return [x for x in v if x != None]
    return [v]

def _access(annotation, key = "value"):
    # "none" for AccessLevel.NONE, which generates nothing.
    level = _value(annotation, key, "PUBLIC")
    if level == "NONE":
        return "none"
    return _ACCESS.get(level, "public")

def _simple(name):
    return name.split(".")[-1]

# ── lombok.config ───────────────────────────────────────────────────────────

def _lines(f):
    # A file's lines as Lombok applies them: the files its import lines name
    # first, in the order written, then its own.
    lines = []
    for i in f.imports:
        lines.extend(i.text.splitlines())
    lines.extend(f.text.splitlines())
    return lines

def _config(cls):
    # Nearest file first; the files past one that sets
    # `config.stopBubbling = true` don't apply. A nearer file wins, so the
    # files are applied farthest first.
    chosen = []
    for f in cls.config:
        lines = _lines(f)
        chosen.append(lines)
        stop = False
        for line in lines:
            key, _, value = line.partition("=")
            if key.strip().lower() == "config.stopbubbling" and value.strip().lower() == "true":
                stop = True
        if stop:
            break
    out = {}
    for lines in reversed(chosen):
        for raw in lines:
            line = raw.strip()
            if line == "" or line.startswith("#") or line.startswith("import ") or line.startswith("import\t"):
                continue
            if line.startswith("clear "):
                out.pop(line[6:].strip().lower(), None)
                continue
            if "+=" in line:
                key, _, value = line.partition("+=")
                key = key.strip().lower()
                current = out.get(key, [])
                if type(current) != "list":
                    current = [current]
                out[key] = current + [value.strip()]
                continue
            if "-=" in line:
                key, _, value = line.partition("-=")
                key = key.strip().lower()
                current = out.get(key, [])
                if type(current) == "list":
                    out[key] = [v for v in current if v != value.strip()]
                continue
            if "=" in line:
                key, _, value = line.partition("=")
                out[key.strip().lower()] = value.strip()
    return out

def _flag(cfg, key):
    v = cfg.get(key)
    if type(v) == "list":
        return False
    return v != None and v.lower() == "true"

def _setting(cfg, key, default):
    v = cfg.get(key)
    if v == None or type(v) == "list":
        return default
    return v

def _config_list(cfg, key):
    v = cfg.get(key)
    if v == None:
        return []
    if type(v) == "list":
        return v
    return [p.strip() for p in v.split(",") if p.strip() != ""]

# ── Fields ──────────────────────────────────────────────────────────────────

def _is_boolean(t):
    return t.kind == "primitive" and t.name == "boolean"

def _takes_part(f):
    return "static" not in f.modifiers and not f.name.startswith("$")

def _fields(cls):
    if cls.kind == "record":
        return [struct(
            name = c.name,
            type = c.type,
            modifiers = ["final"],
            annotations = c.annotations,
            has_initializer = False,
            access = "private",
            slot = None,
        ) for c in cls.record_components]
    return [f for f in cls.fields if _takes_part(f)]

def _field_defaults(cls, cfg):
    # (level, makeFinal): what @FieldDefaults, @Value and the configuration
    # make of a field that declares no access and isn't final.
    fd = _find(cls.annotations, _FIELD_DEFAULTS)
    level = None
    make_final = False
    if fd != None:
        lvl = _value(fd, "level", "NONE")
        if lvl != "NONE":
            level = _ACCESS.get(lvl)
        make_final = _value(fd, "makeFinal", False)
    if _find(cls.annotations, _VALUE) != None:
        level = level or "private"
        make_final = True
    if _flag(cfg, "lombok.fielddefaults.defaultprivate"):
        level = level or "private"
    if _flag(cfg, "lombok.fielddefaults.defaultfinal"):
        make_final = True
    return (level, make_final)

def _is_final(cls, cfg, f):
    if "final" in f.modifiers:
        return True
    if cls.kind == "record":
        return True
    _, make_final = _field_defaults(cls, cfg)
    return make_final and _find(f.annotations, _NON_FINAL) == None

def _tolerated(m):
    return _find(m.annotations, _TOLERATE) != None

def _declares(cls, name, count):
    lower = name.lower()
    for m in cls.methods:
        if m.name.lower() == lower and len(m.params) == count and not _tolerated(m):
            return True
    return False

def _self_type(cls):
    return class_type(cls.name, [type_var(tp.name) for tp in cls.type_params])

def _own_type_params(cls):
    return [type_param(tp.name, tp.bounds) for tp in cls.type_params]

def _params(fields):
    return [param(f.name, f.type) for f in fields]

# ── Accessors ───────────────────────────────────────────────────────────────

def _accessors_of(cls, cfg, f):
    # (fluent, chain, prefixes, makeFinal) for the field: its @Accessors,
    # else the class's, else the configuration.
    a = _find(f.annotations, _ACCESSORS) or _find(cls.annotations, _ACCESSORS)
    fluent = _flag(cfg, "lombok.accessors.fluent")
    chain = _flag(cfg, "lombok.accessors.chain")
    make_final = _flag(cfg, "lombok.accessors.makefinal")
    prefixes = _config_list(cfg, "lombok.accessors.prefix")
    if a != None:
        fluent = _value(a, "fluent", fluent)
        chain = _value(a, "chain", fluent or chain)
        make_final = _value(a, "makeFinal", make_final)
        if a.values.get("prefix") != None:
            prefixes = _list(a, "prefix")
    elif fluent and cfg.get("lombok.accessors.chain") == None:
        chain = True
    return (fluent, chain, prefixes, make_final)

def _on_x(annotation, key):
    # The annotations `onMethod_`, `onParam_` or `onConstructor_` puts on a
    # generated member, written `key_ = @A`, `key_ = {@A, @B}` or, in the
    # older form, `key = @__({@A, @B})`.
    if annotation == None:
        return []
    out = []
    for k in [key, key + "_"]:
        v = annotation.values.get(k)
        if v == None:
            continue
        values = v if type(v) == "list" else [v]
        for a in values:
            if type(a) != "struct":
                continue
            if _simple(a.name).startswith("__"):
                inner = a.values.get("value")
                if inner != None:
                    out.extend([x for x in (inner if type(inner) == "list" else [inner]) if type(x) == "struct"])
            else:
                out.append(a)
    return out

def _uses_on_x(annotation):
    if annotation == None:
        return False
    for key in ["onMethod", "onParam", "onConstructor"]:
        if annotation.values.get(key) != None or annotation.values.get(key + "_") != None:
            return True
    return False

def _strip_prefix(name, prefixes):
    # The field's name without the first prefix that fits, or None when
    # none does.
    if len(prefixes) == 0:
        return name
    for p in prefixes:
        if p == "":
            return name
        if name.startswith(p) and len(name) > len(p):
            c = name[len(p)]
            if p[-1].isalpha() and c.islower():
                continue
            rest = name[len(p):]
            return rest[0].lower() + rest[1:]
    return None

def _capitalize(cfg, name):
    beanspec = _setting(cfg, "lombok.accessors.capitalization", "basic").lower() == "beanspec"
    if beanspec and len(name) > 1 and name[1].isupper():
        return name
    return name[0].upper() + name[1:]

def _base_name(f, name):
    # A boolean field named `isOpen` gives `isOpen()` and `setOpen`.
    if _is_boolean(f.type) and len(name) > 2 and name.startswith("is") and name[2].isupper():
        return name[2:]
    return name

def _getter_name(cls, cfg, f, base, fluent):
    if fluent:
        return base
    if _is_boolean(f.type) and not _flag(cfg, "lombok.getter.noisprefix"):
        return "is" + _capitalize(cfg, _base_name(f, base))
    return "get" + _capitalize(cfg, base)

def _setter_name(cls, cfg, f, base, fluent):
    if fluent:
        return base
    return "set" + _capitalize(cfg, _base_name(f, base))

def _accessors(cls, cfg, out):
    getter_on_class = _find(cls.annotations, _GETTER)
    setter_on_class = _find(cls.annotations, _SETTER)
    with_on_class = _find_any(cls.annotations, [_WITH, _WITH_X])
    value = _find(cls.annotations, _VALUE)
    data = _find(cls.annotations, _DATA)
    for f in _fields(cls):
        fluent, chain, prefixes, make_final = _accessors_of(cls, cfg, f)
        base = _strip_prefix(f.name, prefixes)

        getter = _find(f.annotations, _GETTER)
        g_access = None
        g_from = getter
        if getter != None:
            g_access = _access(getter)
        elif getter_on_class != None and cls.kind != "record":
            g_access = _access(getter_on_class)
            g_from = getter_on_class
        elif (value != None or data != None) and cls.kind != "record":
            g_access = "public"

        setter = _find(f.annotations, _SETTER)
        s_access = None
        s_from = setter
        if not _is_final(cls, cfg, f) and cls.kind != "record":
            if setter != None:
                s_access = _access(setter)
            elif setter_on_class != None:
                s_access = _access(setter_on_class)
                s_from = setter_on_class
            elif data != None:
                s_access = "public"

        _getter_and_setter(cls, cfg, f, out, base, fluent, chain, make_final, (g_access, g_from), (s_access, s_from), False)
        if base == None:
            continue

        wither = _find_any(f.annotations, [_WITH, _WITH_X])
        w_access = None
        w_from = wither or with_on_class
        if wither != None:
            w_access = _access(wither)
        elif with_on_class != None:
            w_access = _access(with_on_class)
        initialized_final = _is_final(cls, cfg, f) and f.has_initializer
        if w_access not in (None, "none") and initialized_final:
            if wither != None:
                out.append(report(
                    "Not generating with" + _capitalize(cfg, _base_name(f, base)) + " for this field: With methods cannot be generated for final, initialized fields.",
                    cause = f.name,
                    error = False,
                ))
        elif w_access not in (None, "none"):
            name = "with" + _capitalize(cfg, _base_name(f, base))
            if not _declares(cls, name, 1):
                out.append(method(
                    name,
                    _self_type(cls),
                    [param(f.name, f.type, annotations = _on_x(w_from, "onParam"))],
                    access = w_access,
                    cause = f.name,
                    final = make_final,
                    annotations = _on_x(w_from, "onMethod"),
                ))

        with_by = _find(f.annotations, _WITH_BY) or _find(cls.annotations, _WITH_BY)
        b_access = _access(with_by) if with_by != None else None
        if b_access not in (None, "none") and not initialized_final:
            name = "with" + _capitalize(cfg, _base_name(f, base)) + "By"
            if not _declares(cls, name, 1):
                out.append(method(
                    name,
                    _self_type(cls),
                    [param("transformer", _transformer_type(f.type))],
                    access = b_access,
                    cause = f.name,
                    final = make_final,
                    annotations = _on_x(with_by, "onMethod"),
                ))

    # A static field gets accessors from its own `@Getter` and `@Setter`
    # alone, because Lombok's class-level annotations skip it, and they are
    # static, never chained and never final (`JavacHandlerUtil`'s
    # `shouldReturnThis` and `shouldMakeFinal`).
    for f in cls.fields:
        if "static" not in f.modifiers or f.name.startswith("$"):
            continue
        getter = _find(f.annotations, _GETTER)
        setter = _find(f.annotations, _SETTER)
        if getter == None and setter == None:
            continue
        fluent, _, prefixes, _ = _accessors_of(cls, cfg, f)
        g_access = _access(getter) if getter != None else None
        s_access = _access(setter) if setter != None and not _is_final(cls, cfg, f) else None
        _getter_and_setter(cls, cfg, f, out, _strip_prefix(f.name, prefixes), fluent, False, False, (g_access, getter), (s_access, setter), True)

def _getter_and_setter(cls, cfg, f, out, base, fluent, chain, make_final, getter, setter, static):
    # The getter and setter of field `f`, its name stripped of its prefix
    # to `base`, where `getter` and `setter` are each the access level to
    # generate at and the annotation that asks for it, and `static` makes
    # them static, as Lombok makes the accessors of a static field.
    g_access, g_from = getter
    s_access, s_from = setter
    own_getter = _find(f.annotations, _GETTER)
    if own_getter != None and _value(own_getter, "lazy", False):
        if "private" != f.access or "final" not in f.modifiers:
            out.append(report("'lazy' requires the field to be private and final.", cause = f.name, annotation = _GETTER))
            g_access = None
        elif f.slot != None:
            # The field holds the value once computed, so the class body
            # reads it as Lombok's holder (REQ-1493).
            out.append(modify(slot = f.slot, type = class_type("java.util.concurrent.atomic.AtomicReference", [_OBJECT])))

    if base == None:
        if g_access not in (None, "none"):
            out.append(report("Not generating getter for this field: It does not fit your @Accessors prefix list.", cause = f.name, error = False))
        if s_access not in (None, "none"):
            out.append(report("Not generating setter for this field: It does not fit your @Accessors prefix list.", cause = f.name, error = False))
        return

    if g_access not in (None, "none"):
        name = _getter_name(cls, cfg, f, base, fluent)
        if not _declares(cls, name, 0):
            out.append(method(
                name,
                f.type,
                access = g_access,
                static = static,
                cause = f.name,
                final = make_final,
                annotations = _on_x(g_from, "onMethod"),
            ))

    if s_access not in (None, "none"):
        name = _setter_name(cls, cfg, f, base, fluent)
        returns = _self_type(cls) if chain else primitive_type("void")
        if not _declares(cls, name, 1):
            out.append(method(
                name,
                returns,
                [param(f.name, f.type, annotations = _on_x(s_from, "onParam"))],
                access = s_access,
                static = static,
                cause = f.name,
                final = make_final,
                annotations = _on_x(s_from, "onMethod"),
            ))

def _boxed(name):
    return {"boolean": "Boolean", "byte": "Byte", "short": "Short", "char": "Character", "int": "Integer", "long": "Long", "float": "Float", "double": "Double"}[name]

def _transformer_type(t):
    # The function `@WithBy`'s method takes, by the field's type.
    if t.kind == "primitive":
        if t.name in ("int", "char", "byte", "short"):
            return class_type("java.util.function.IntUnaryOperator")
        if t.name == "long":
            return class_type("java.util.function.LongUnaryOperator")
        if t.name in ("double", "float"):
            return class_type("java.util.function.DoubleUnaryOperator")
        return class_type("java.util.function.UnaryOperator", [class_type("java.lang." + _boxed(t.name))])
    return class_type("java.util.function.Function", [wildcard_type("super", t), wildcard_type("extends", t)])

# ── Modifier changes ────────────────────────────────────────────────────────

def _modifiers(cls, cfg, out):
    if cls.kind != "class":
        return
    if _find(cls.annotations, _UTILITY) != None:
        out.append(modify(final = True))
        for f in cls.fields:
            if "static" not in f.modifiers:
                out.append(modify(slot = f.slot, static = True))
        for m in cls.methods:
            if "static" not in m.modifiers:
                out.append(modify(slot = m.slot, static = True))
        for n in cls.nested:
            out.append(modify(slot = n.slot, static = True))
        if len(cls.constructors) == 0:
            out.append(constructor(access = "private"))
        return
    value = _find(cls.annotations, _VALUE)
    if value != None and _find(cls.annotations, _NON_FINAL) == None and "final" not in cls.modifiers:
        out.append(modify(final = True))
    level, make_final = _field_defaults(cls, cfg)
    for f in cls.fields:
        if not _takes_part(f):
            continue
        access = None
        if level != None and f.access == "package" and _find(f.annotations, _PACKAGE_PRIVATE) == None:
            access = level
        final = None
        if make_final and "final" not in f.modifiers and _find(f.annotations, _NON_FINAL) == None:
            final = True
        if access != None or final != None:
            out.append(modify(slot = f.slot, access = access, final = final))

# ── Constructors ────────────────────────────────────────────────────────────

def _required(cls, cfg, f):
    if f.has_initializer:
        return False
    return _is_final(cls, cfg, f) or _find(f.annotations, _NON_NULL) != None

def _constructor(cls, out, annotation, fields, assigns):
    # `assigns` names the fields the constructor Lombok writes assigns, which
    # the flow check reads to report a blank final field it leaves unset at
    # the annotation, as javac does.
    access = _access(annotation, "access")
    if access == "none":
        return
    static_name = _value(annotation, "staticName", "")
    on = _on_x(annotation, "onConstructor")
    origin = annotation.qualified_name
    if static_name:
        out.append(constructor(_params(fields), access = "private", annotations = on, assigns = assigns, origin = origin))
        out.append(method(
            static_name,
            _self_type(cls),
            _params(fields),
            static = True,
            type_params = _own_type_params(cls),
        ))
    else:
        out.append(constructor(_params(fields), access = access, annotations = on, assigns = assigns, origin = origin))

def _names(fields):
    return [f.name for f in fields]

def _assignable(cls, cfg, f):
    # A final field with an initializer takes no argument, unless
    # @Builder.Default moves its initializer into the builder.
    if not (_is_final(cls, cfg, f) and f.has_initializer):
        return True
    return _find(f.annotations, _BUILDER_DEFAULT) != None

def _assignable_fields(cls, cfg):
    return [f for f in _fields(cls) if _assignable(cls, cfg, f)]

def _constructors(cls, cfg, out):
    if cls.kind != "class":
        return
    fields = _assignable_fields(cls, cfg)
    required = [f for f in fields if _required(cls, cfg, f)]
    no_args = _find(cls.annotations, _NO_ARGS)
    all_args = _find(cls.annotations, _ALL_ARGS)
    required_args = _find(cls.annotations, _REQUIRED_ARGS)
    if no_args != None:
        # `force = true` gives every field its default value.
        forced = [f for f in cls.fields if "static" not in f.modifiers] if _value(no_args, "force", False) else []
        _constructor(cls, out, no_args, [], _names(forced))
    if all_args != None:
        _constructor(cls, out, all_args, fields, _names(fields))
    if required_args != None:
        _constructor(cls, out, required_args, required, _names(required))
    if _find(cls.annotations, _STANDARD_EXCEPTION) != None:
        throwable = class_type("java.lang.Throwable")
        for ps in [[], [param("message", _STRING)], [param("cause", throwable)], [param("message", _STRING), param("cause", throwable)]]:
            if not _declares_constructor(cls, ps):
                out.append(constructor(ps))
    if no_args != None or all_args != None or required_args != None:
        return
    value_or_data = _find(cls.annotations, _VALUE) != None or _find(cls.annotations, _DATA) != None
    # `lombok.noArgsConstructor.extraPrivate` adds a private no-argument
    # constructor to a `@Value` or `@Data` class that extends nothing and
    # declares none, whatever else it gets.
    generated = None
    if len(cls.constructors) == 0:
        if _find(cls.annotations, _BUILDER) != None:
            generated = constructor(_params(fields), access = "package", assigns = _names(fields), origin = _BUILDER)
        elif _find(cls.annotations, _VALUE) != None:
            generated = constructor(_params(fields), assigns = _names(fields), origin = _VALUE)
        elif _find(cls.annotations, _DATA) != None:
            generated = constructor(_params(required), assigns = _names(required), origin = _DATA)
    no_args_already = _declares_constructor(cls, []) or (generated != None and len(generated.params) == 0)
    if value_or_data and cls.superclass == None and _flag(cfg, "lombok.noargsconstructor.extraprivate") and not no_args_already:
        out.append(constructor(access = "private"))
    if generated != None:
        out.append(generated)

def _declares_constructor(cls, ps):
    for c in cls.constructors:
        if len(c.params) != len(ps):
            continue
        same = True
        for i in range(len(ps)):
            written = c.params[i].type
            if written.kind != "class" or _simple(written.name) != _simple(ps[i].type.name):
                same = False
        if same:
            return True
    return False

# ── equals, hashCode, toString ──────────────────────────────────────────────

def _object_methods(cls, out):
    if cls.kind == "record" or cls.kind == "enum" or cls.kind == "interface" or cls.kind == "annotation":
        return
    value = _find(cls.annotations, _VALUE)
    data = _find(cls.annotations, _DATA)
    equals = _find(cls.annotations, _EQUALS)
    to_string = _find(cls.annotations, _TO_STRING)
    if value != None or data != None or equals != None:
        if not _declares(cls, "equals", 1):
            out.append(method("equals", primitive_type("boolean"), [param("o", _OBJECT)]))
        final = "final" in cls.modifiers or (value != None and _find(cls.annotations, _NON_FINAL) == None)
        if not final and not _declares(cls, "canEqual", 1):
            out.append(method("canEqual", primitive_type("boolean"), [param("other", _OBJECT)], access = "protected"))
        if not _declares(cls, "hashCode", 0):
            out.append(method("hashCode", primitive_type("int")))
    if value != None or data != None or to_string != None:
        if not _declares(cls, "toString", 0):
            out.append(method("toString", _STRING))

# ── Builder ─────────────────────────────────────────────────────────────────

def _singular_name(plural, singular_auto):
    if plural.endswith("ies") and len(plural) > 3:
        return plural[:-3] + "y"
    if plural.endswith("s") and len(plural) > 1:
        return plural[:-1]
    return None

_LIST_KINDS = ["List", "Collection", "Iterable", "Set", "SortedSet", "NavigableSet", "ImmutableList", "ImmutableCollection", "ImmutableSet", "ImmutableSortedSet"]
_MAP_KINDS = ["Map", "SortedMap", "NavigableMap", "ImmutableMap", "ImmutableSortedMap", "ImmutableBiMap"]

def _element(t, i):
    if t.kind == "class" and len(t.args) > i:
        a = t.args[i]
        if a.kind == "wildcard":
            if a.bound == "extends":
                return a.type
            return _OBJECT
        return a
    return _OBJECT

def _builder_setters(cfg, name, t, cause, annotations, builder_type, access, prefix, copied = []):
    # The builder methods for one field or parameter: one setter, or the
    # three @Singular gives a collection. `copied` are the annotations
    # `@Jacksonized` copies from the field onto its setter.
    singular = _find(annotations, _SINGULAR)
    setter = (prefix + name[0].upper() + name[1:]) if prefix else name
    if singular == None or t.kind != "class":
        return [method(setter, builder_type, [param(name, t)], access = access, cause = cause, annotations = copied)], []
    kind = _simple(t.name)
    one = _value(singular, "value", "")
    if one == "":
        if _setting(cfg, "lombok.singular.auto", "true").lower() == "false":
            return [], [report("Can't singularize this name; please specify the singular explicitly (i.e. @Singular(\"sheep\"))", cause = cause, error = False)]
        one = _singular_name(name, True)
        if one == None:
            return [], [report("Can't singularize this name; please specify the singular explicitly (i.e. @Singular(\"sheep\"))", cause = cause, error = False)]
    one_setter = (prefix + one[0].upper() + one[1:]) if prefix else one
    clear = "clear" + name[0].upper() + name[1:]
    if kind in _MAP_KINDS:
        k = _element(t, 0)
        v = _element(t, 1)
        all_type = class_type("java.util.Map", [wildcard_type("extends", k), wildcard_type("extends", v)])
        adders = [
            method(one_setter, builder_type, [param(one + "Key", k), param(one + "Value", v)], access = access, cause = cause),
            method(setter, builder_type, [param(name, all_type)], access = access, cause = cause),
        ]
    elif kind in _LIST_KINDS:
        e = _element(t, 0)
        all_type = class_type("java.util.Collection", [wildcard_type("extends", e)])
        adders = [
            method(one_setter, builder_type, [param(one, e)], access = access, cause = cause),
            method(setter, builder_type, [param(name, all_type)], access = access, cause = cause),
        ]
    else:
        return [method(setter, builder_type, [param(name, t)], access = access, cause = cause)], []
    adders.append(method(clear, builder_type, access = access, cause = cause))
    return adders, []

def _builder_class_name(cls, cfg, builder, target_name):
    written = _value(builder, "builderClassName", "")
    if written:
        return written
    pattern = _setting(cfg, "lombok.builder.classname", "*Builder")
    return pattern.replace("*", target_name)

def _builder(cls, cfg, out, builder, items, target, type_params, on_class):
    # `items` are (name, type, cause, annotations); `target` the type
    # build() returns.
    target_name = _simple(target.name) if target.kind == "class" else cls.name
    builder_name = _builder_class_name(cls, cfg, builder, target_name)
    builder_method = _value(builder, "builderMethodName", "builder")
    build_method = _value(builder, "buildMethodName", "build")
    prefix = _value(builder, "setterPrefix", "")
    access = _access(builder, "access")
    if access == "none":
        access = "public"
    builder_type = class_type(builder_name, [type_var(tp.name) for tp in type_params])
    jackson = _jackson(cls, cfg, out) if on_class else None

    members = [constructor(access = "package")]
    for name, t, cause, annotations in items:
        setters, reports = _builder_setters(cfg, name, t, cause, annotations, builder_type, access, prefix, _jackson_copies(jackson, annotations))
        members.extend(setters)
        out.extend(reports)
    members.append(method(build_method, target, access = access))
    members.append(method("toString", _STRING))
    builder_annotations = []
    if jackson != None:
        builder_annotations = _jackson_builder_annotations(cls, jackson, build_method)
        out.append(modify(annotations = _jackson_deserialize(jackson, cls, builder_name)))
    out.append(nested_class(builder_name, members, access = access, type_params = type_params, annotations = builder_annotations))

    if builder_method and not _declares(cls, builder_method, 0):
        out.append(method(builder_method, builder_type, access = access, static = True, type_params = type_params))
    if _value(builder, "toBuilder", False) and not _declares(cls, "toBuilder", 0):
        out.append(method("toBuilder", builder_type, access = access))

def _builders(cls, cfg, out):
    builder = _find(cls.annotations, _BUILDER)
    if builder != None:
        fields = _assignable_fields(cls, cfg)
        items = [(f.name, f.type, f.name, f.annotations) for f in fields]
        _builder(cls, cfg, out, builder, items, _self_type(cls), _own_type_params(cls), True)
        for f in fields:
            if _find(f.annotations, _BUILDER_DEFAULT) != None:
                out.append(method(
                    "$default$" + f.name,
                    f.type,
                    access = "private",
                    static = True,
                    type_params = _own_type_params(cls),
                    cause = f.name,
                ))
    for c in cls.constructors:
        b = _find(c.annotations, _BUILDER)
        if b != None:
            items = [(p.name, p.type, None, p.annotations) for p in c.params]
            _builder(cls, cfg, out, b, items, _self_type(cls), _own_type_params(cls) + [type_param(tp.name, tp.bounds) for tp in c.type_params], False)
    for m in cls.methods:
        b = _find(m.annotations, _BUILDER)
        if b != None and "static" in m.modifiers:
            items = [(p.name, p.type, None, p.annotations) for p in m.params]
            _builder(cls, cfg, out, b, items, m.returns, [type_param(tp.name, tp.bounds) for tp in m.type_params], False)

def _fresh(names, wanted):
    name = wanted
    n = 2
    for _ in range(100):
        if name not in names:
            return name
        name = wanted + str(n)
        n += 1
    return name

def _super_builder(cls, cfg, out):
    sb = _find(cls.annotations, _SUPER_BUILDER)
    if sb == None or cls.kind != "class":
        return
    taken = [cls.name] + [tp.name for tp in cls.type_params] + [_simple(f.type.name) for f in cls.fields if f.type.kind == "class"]
    c = _fresh(taken, "C")
    b = _fresh(taken + [c], "B")
    builder_name = cls.name + "Builder"
    builder_method = _value(sb, "builderMethodName", "builder")
    build_method = _value(sb, "buildMethodName", "build")
    prefix = _value(sb, "setterPrefix", "")
    any_builder = class_type(builder_name, [type_var(tp.name) for tp in cls.type_params] + [wildcard_type(), wildcard_type()])
    self_b = type_var(b)
    tps = _own_type_params(cls) + [
        type_param(c, [_self_type(cls)]),
        type_param(b, [class_type(builder_name, [type_var(tp.name) for tp in cls.type_params] + [type_var(c), type_var(b)])]),
    ]
    superclass = None
    if cls.superclass != None and cls.superclass.kind == "class":
        parent = cls.superclass
        superclass = class_type(parent.name + "." + _simple(parent.name) + "Builder", parent.args + [type_var(c), type_var(b)])
    jackson = _jackson(cls, cfg, out)
    to_builder = _value(sb, "toBuilder", False)
    members = [constructor()]
    for f in _assignable_fields(cls, cfg):
        setters, reports = _builder_setters(cfg, f.name, f.type, f.name, f.annotations, self_b, "public", prefix, _jackson_copies(jackson, f.annotations))
        members.extend(setters)
        out.extend(reports)
    if to_builder:
        members.append(method("$fillValuesFrom", self_b, [param("instance", type_var(c))], access = "protected"))
        members.append(method("$fillValuesFromInstanceIntoBuilder", primitive_type("void"), [param("instance", _self_type(cls)), param("b", any_builder)], access = "private", static = True, type_params = _own_type_params(cls)))
    members.append(method("self", self_b, access = "protected", abstract = True))
    members.append(method(build_method, type_var(c), abstract = True))
    members.append(method("toString", _STRING))
    out.append(nested_class(builder_name, members, type_params = tps, superclass = superclass, abstract = True))
    out.append(constructor([param("b", any_builder)], access = "protected"))
    if "abstract" in cls.modifiers:
        # An abstract class has no builder of its own to make.
        return
    impl_name = builder_name + "Impl"
    own_args = [type_var(tp.name) for tp in cls.type_params]
    impl_type = class_type(impl_name, own_args)
    impl_annotations = []
    if jackson != None:
        impl_annotations = _jackson_builder_annotations(cls, jackson, build_method)
        out.append(modify(annotations = _jackson_deserialize(jackson, cls, impl_name)))
    out.append(nested_class(
        impl_name,
        [
            constructor(access = "private"),
            method("self", impl_type, access = "protected"),
            method(build_method, _self_type(cls)),
        ],
        access = "package" if jackson != None else "private",
        final = True,
        type_params = _own_type_params(cls),
        superclass = class_type(builder_name, own_args + [_self_type(cls), impl_type]),
        annotations = impl_annotations,
    ))
    if builder_method and not _declares(cls, builder_method, 0):
        out.append(method(builder_method, any_builder, static = True, type_params = _own_type_params(cls)))
    if to_builder and not _declares(cls, "toBuilder", 0):
        out.append(method("toBuilder", any_builder))

# ── Jacksonized ─────────────────────────────────────────────────────────────

# The class's Jackson annotations `@Jacksonized` copies to the builder, and
# the field's it copies to the builder's setter.
_JACKSON_TYPE_COPIES = ["JsonIgnoreProperties", "JsonIgnoreType", "JsonPropertyOrder", "JsonRootName", "JsonSubTypes", "JsonTypeInfo", "JsonTypeName", "JsonView", "JsonNaming", "JsonAutoDetect", "JsonFormat", "JsonInclude", "JsonClassDescription"]
_JACKSON_FIELD_COPIES = ["JsonProperty", "JsonAlias", "JsonFormat", "JsonIgnore", "JsonInclude", "JsonView", "JsonSetter", "JsonDeserialize", "JsonSerialize", "JsonKey", "JsonValue", "JsonManagedReference", "JsonBackReference", "JsonUnwrapped", "JsonAnySetter", "JsonMerge", "JsonTypeInfo", "JsonSubTypes", "JsonIgnoreProperties", "JsonPropertyDescription"]

def _jackson(cls, cfg, out):
    # The Jackson versions `@Jacksonized` writes for, or None when the class
    # carries none. Lombok asks which version when the configuration names
    # none, and writes Jackson 2's.
    j = _find(cls.annotations, _JACKSONIZED)
    if j == None:
        return None
    versions = _config_list(cfg, "lombok.jacksonized.jacksonversion")
    if len(versions) == 0:
        out.append(report("Ambiguous: Jackson2 and Jackson3 exist; define which variant(s) you want in 'lombok.config'. See https://projectlombok.org/features/experimental/Jacksonized", error = False, annotation = _JACKSONIZED))
        return ["2"]
    return versions

def _databind(version):
    return "tools.jackson.databind.annotation." if version == "3" else "com.fasterxml.jackson.databind.annotation."

def _jackson_deserialize(jackson, cls, builder_name):
    return [annotation(_databind(v) + "JsonDeserialize", {"builder": class_type(cls.name + "." + builder_name)}) for v in jackson]

def _is_jackson(a, names):
    q = a.qualified_name or a.name
    return (q.startswith("com.fasterxml.jackson.") or q.startswith("tools.jackson.")) and _simple(q) in names

def _jackson_builder_annotations(cls, jackson, build_method):
    pojo = [annotation(_databind(v) + "JsonPOJOBuilder", {"withPrefix": "", "buildMethodName": build_method}) for v in jackson]
    return [a for a in cls.annotations if _is_jackson(a, _JACKSON_TYPE_COPIES)] + pojo

def _jackson_copies(jackson, annotations):
    if jackson == None:
        return []
    return [a for a in annotations if _is_jackson(a, _JACKSON_FIELD_COPIES)]

# ── Other members ───────────────────────────────────────────────────────────

def _loggers(cls, cfg, out):
    name = _setting(cfg, "lombok.log.fieldname", "log")
    is_static = _setting(cfg, "lombok.log.fieldisstatic", "true").lower() != "false"
    for a in cls.annotations:
        logger = _LOGGERS.get(a.qualified_name)
        if a.qualified_name == _CUSTOM_LOG:
            declaration = _setting(cfg, "lombok.log.custom.declaration", "")
            if declaration == "":
                out.append(report("The @CustomLog is not configured; please set lombok.log.custom.declaration in lombok.config."))
                continue
            logger = declaration.split(" ")[0]
        if logger != None:
            out.append(field(name, class_type(logger), static = is_static, final = True))

def _upper_snake(name):
    # `someField` as `SOME_FIELD`: each upper-case letter after the first
    # character starts a word.
    out = ""
    for i in range(len(name)):
        c = name[i]
        if i > 0 and c.isupper():
            out += "_"
        out += c.upper()
    return out

def _field_name_constants(cls, cfg, out):
    fnc = _find(cls.annotations, _FIELD_NAME_CONSTANTS)
    if fnc == None:
        return
    as_enum = _value(fnc, "asEnum", False)
    inner = _value(fnc, "innerTypeName", "") or _setting(cfg, "lombok.fieldnameconstants.innertypename", "Fields")
    access = _access(fnc, "level")
    if access == "none":
        return
    only_included = _value(fnc, "onlyExplicitlyIncluded", False)
    fields = []
    for f in cls.fields:
        if not _takes_part(f) or _find(f.annotations, _X + "FieldNameConstants.Exclude") != None:
            continue
        if only_included and _find(f.annotations, _X + "FieldNameConstants.Include") == None:
            continue
        fields.append(f)
    upper = _flag(cfg, "lombok.fieldnameconstants.uppercase")
    # Each pair is the generated name and the field's own, which a `Fields`
    # constant holds whatever the case. Two fields whose upper-case names
    # are one generate it once, for the first, as Lombok does.
    names = []
    taken = {}
    for f in fields:
        n = _upper_snake(f.name) if upper else f.name
        if n not in taken:
            taken[n] = True
            names.append((n, f.name))
    if as_enum:
        out.append(nested_class(
            inner,
            [enum_constant(n, cause = cause) for n, cause in names],
            access = access,
            kind = "enum",
        ))
    else:
        out.append(nested_class(
            inner,
            [field(n, _STRING, access = "public", static = True, final = True, cause = cause, constant = cause) for n, cause in names],
            access = access,
            final = True,
        ))

def _locks(cls, out):
    instance = False
    static = False
    lock = None
    for m in cls.methods:
        s = _find(m.annotations, _SYNCHRONIZED)
        if s != None and _value(s, "value", "") == "":
            if "static" in m.modifiers:
                static = True
            else:
                instance = True
        for kind, t in [(_LOCKED, "java.util.concurrent.locks.Lock"), (_LOCKED_READ, "java.util.concurrent.locks.ReadWriteLock"), (_LOCKED_WRITE, "java.util.concurrent.locks.ReadWriteLock")]:
            l = _find(m.annotations, kind)
            if l != None and _value(l, "value", "") == "":
                lock = (t, "static" in m.modifiers)
    if instance:
        out.append(field("$lock", _OBJECT, final = True))
    if static:
        out.append(field("$LOCK", _OBJECT, static = True, final = True))
    if lock != None:
        out.append(field("$LOCK" if lock[1] else "$lock", class_type(lock[0]), static = lock[1], final = True))

# ── Facts ───────────────────────────────────────────────────────────────────

def _facts(cls, out):
    for m in cls.methods + cls.constructors:
        s = _find(m.annotations, _SNEAKY)
        if s != None:
            out.append(sneaky_throws(m.slot, _list(s, "value")))
    ext = _find(cls.annotations, _EXTENSION_METHOD)
    if ext != None:
        types = _list(ext, "value")
        if len(types) > 0:
            out.append(extension_methods(types, suppress_base_methods = _value(ext, "suppressBaseMethods", True)))
    for f in cls.fields:
        d = _find_any(f.annotations, [_DELEGATE, _DELEGATE_OLD])
        if d != None:
            out.append(delegate(f.name, types = _list(d, "types"), excludes = _list(d, "excludes")))
    for c in cls.record_components:
        d = _find_any(c.annotations, [_DELEGATE, _DELEGATE_OLD])
        if d != None:
            out.append(delegate(c.name, types = _list(d, "types"), excludes = _list(d, "excludes")))

# ── flagUsage ───────────────────────────────────────────────────────────────

_ANY_CONSTRUCTOR = ("anyConstructor", "any @xArgsConstructor")
_ANY_LOG = ("log", "any @Log")
_ANY_EXPERIMENTAL = ("experimental", "any lombok.experimental feature")

# Each feature's own `lombok.<key>.flagUsage`, the name its message gives,
# and the general key that also covers it, if one does.
_FEATURES = {
    _GETTER: ("getter", "@Getter", None),
    _SETTER: ("setter", "@Setter", None),
    _WITH: ("with", "@With", None),
    _WITH_X: ("with", "@Wither", None),
    _WITH_BY: ("withBy", "@WithBy", _ANY_EXPERIMENTAL),
    _VALUE: ("value", "@Value", None),
    _DATA: ("data", "@Data", None),
    _BUILDER: ("builder", "@Builder", None),
    _SUPER_BUILDER: ("superBuilder", "@SuperBuilder", _ANY_EXPERIMENTAL),
    _NO_ARGS: ("noArgsConstructor", "@NoArgsConstructor", _ANY_CONSTRUCTOR),
    _ALL_ARGS: ("allArgsConstructor", "@AllArgsConstructor", _ANY_CONSTRUCTOR),
    _REQUIRED_ARGS: ("requiredArgsConstructor", "@RequiredArgsConstructor", _ANY_CONSTRUCTOR),
    _TO_STRING: ("toString", "@ToString", None),
    _EQUALS: ("equalsAndHashCode", "@EqualsAndHashCode", None),
    _ACCESSORS: ("accessors", "@Accessors", _ANY_EXPERIMENTAL),
    _FIELD_DEFAULTS: ("fieldDefaults", "@FieldDefaults", _ANY_EXPERIMENTAL),
    _UTILITY: ("utilityClass", "@UtilityClass", _ANY_EXPERIMENTAL),
    _FIELD_NAME_CONSTANTS: ("fieldNameConstants", "@FieldNameConstants", _ANY_EXPERIMENTAL),
    _STANDARD_EXCEPTION: ("standardException", "@StandardException", None),
    _EXTENSION_METHOD: ("extensionMethod", "@ExtensionMethod", _ANY_EXPERIMENTAL),
    _DELEGATE: ("delegate", "@Delegate", _ANY_EXPERIMENTAL),
    _DELEGATE_OLD: ("delegate", "@Delegate", None),
    _SNEAKY: ("sneakyThrows", "@SneakyThrows", None),
    _SYNCHRONIZED: ("synchronized", "@Synchronized", None),
    _LOCKED: ("locked", "@Locked", None),
    _LOCKED_READ: ("locked", "@Locked.Read", None),
    _LOCKED_WRITE: ("locked", "@Locked.Write", None),
    _JACKSONIZED: ("jacksonized", "@Jacksonized", _ANY_EXPERIMENTAL),
    _HELPER: ("helper", "@Helper", _ANY_EXPERIMENTAL),
    _CLEANUP: ("cleanup", "@Cleanup", None),
    _NON_NULL: ("nonNull", "@NonNull", None),
    _CUSTOM_LOG: ("log.custom", "@CustomLog", _ANY_LOG),
    "lombok.extern.java.Log": ("log.javaUtilLogging", "@Log", _ANY_LOG),
    "lombok.extern.slf4j.Slf4j": ("log.slf4j", "@Slf4j", _ANY_LOG),
    "lombok.extern.slf4j.XSlf4j": ("log.xslf4j", "@XSlf4j", _ANY_LOG),
    "lombok.extern.log4j.Log4j": ("log.log4j", "@Log4j", _ANY_LOG),
    "lombok.extern.log4j.Log4j2": ("log.log4j2", "@Log4j2", _ANY_LOG),
    "lombok.extern.apachecommons.CommonsLog": ("log.apacheCommons", "@CommonsLog", _ANY_LOG),
    "lombok.extern.jbosslog.JBossLog": ("log.jbosslog", "@JBossLog", _ANY_LOG),
    "lombok.extern.flogger.Flogger": ("log.flogger", "@Flogger", _ANY_LOG),
    _VAL: ("val", "val", None),
    _VAR: ("var", "var", None),
    _VAR_X: ("var", "var", _ANY_EXPERIMENTAL),
}

_SEVERITY = {"error": 2, "warning": 1}

def _flag_level(cfg, key):
    return _SEVERITY.get(_setting(cfg, "lombok." + key.lower() + ".flagusage", "").lower(), 0)

def _flagged(cfg, key, name, general):
    # (error, message) for a feature the configuration flags, or None: the
    # more severe of the feature's own key and the general one, the
    # feature's own on a tie.
    own = _flag_level(cfg, key)
    wide = _flag_level(cfg, general[0]) if general != None else 0
    if own == 0 and wide == 0:
        return None
    if wide > own:
        return (wide == 2, "Use of " + general[1] + " is flagged according to lombok configuration.")
    return (own == 2, "Use of " + name + " is flagged according to lombok configuration.")

def _flag_annotations(cfg, annotations, out, cause = None, slot = None):
    for a in annotations:
        feature = _FEATURES.get(a.qualified_name)
        if feature == None:
            continue
        key, name, general = feature
        flags = [_flagged(cfg, key, name, general)]
        if a.qualified_name == _GETTER and _value(a, "lazy", False):
            flags.append(_flagged(cfg, "getter.lazy", "@Getter(lazy=true)", None))
        for on in ["onMethod", "onParam", "onConstructor"]:
            if a.values.get(on) != None or a.values.get(on + "_") != None:
                flags.append(_flagged(cfg, "onX", name + "(" + on + "=...)", None))
        for flag in flags:
            if flag != None:
                out.append(report(flag[1], cause = cause, slot = slot, error = flag[0], annotation = a.qualified_name))

def _flag_usage(cls, cfg, out):
    # Each flagged feature where it is used, at its annotation (REQ-1490).
    _flag_annotations(cfg, cls.annotations, out)
    for f in cls.fields:
        _flag_annotations(cfg, f.annotations, out, cause = f.name)
    for c in cls.record_components:
        _flag_annotations(cfg, c.annotations, out, cause = c.name)
    for m in cls.methods + cls.constructors:
        _flag_annotations(cfg, m.annotations, out, slot = m.slot)
    # A use in a body or on a parameter, which the class's bodies hold.
    for name in [_VAL, _VAR, _VAR_X, _CLEANUP, _HELPER, _NON_NULL]:
        key, display, general = _FEATURES[name]
        flag = _flagged(cfg, key, display, general)
        if flag != None:
            out.append(report_uses(name, flag[1], error = flag[0]))

# ── callSuper ───────────────────────────────────────────────────────────────

def _extends_object(cls):
    return cls.superclass == None or cls.superclass.name in ("Object", "java.lang.Object")

def _call_super_warnings(cls, cfg, out):
    # Lombok warns where a class with a superclass gets equals, hashCode or
    # toString that doesn't call the superclass's, as
    # `lombok.<feature>.callSuper` asks.
    if cls.kind != "class" or _extends_object(cls):
        return
    equals = _find(cls.annotations, _EQUALS)
    to_string = _find(cls.annotations, _TO_STRING)
    whole = _find(cls.annotations, _DATA) or _find(cls.annotations, _VALUE)
    for explicit, key, default, message in [
        (equals, "lombok.equalsandhashcode.callsuper", "warn", "Generating equals/hashCode implementation but without a call to superclass, even though this class does not extend java.lang.Object. If this is intentional, add '@EqualsAndHashCode(callSuper=false)' to your type."),
        (to_string, "lombok.tostring.callsuper", "skip", "Generating toString implementation but without a call to superclass, even though this class does not extend java.lang.Object. If this is intentional, add '@ToString(callSuper=false)' to your type."),
    ]:
        at = explicit or whole
        if at == None or (explicit != None and explicit.values.get("callSuper") != None):
            continue
        if _setting(cfg, key, default).lower() == "warn":
            out.append(report(message, error = False, annotation = at.qualified_name))

# ── Entry ───────────────────────────────────────────────────────────────────

def _members(cls):
    cfg = _config(cls)
    out = []
    _flag_usage(cls, cfg, out)
    _modifiers(cls, cfg, out)
    _accessors(cls, cfg, out)
    _constructors(cls, cfg, out)
    _object_methods(cls, out)
    _call_super_warnings(cls, cfg, out)
    _builders(cls, cfg, out)
    _super_builder(cls, cfg, out)
    _loggers(cls, cfg, out)
    _field_name_constants(cls, cfg, out)
    _locks(cls, out)
    _facts(cls, out)
    return out

PLUGIN = plugin(
    annotations = [
        _GETTER,
        _SETTER,
        _WITH,
        _WITH_X,
        _WITH_BY,
        _VALUE,
        _DATA,
        _BUILDER,
        _NO_ARGS,
        _ALL_ARGS,
        _REQUIRED_ARGS,
        _TO_STRING,
        _EQUALS,
        _SNEAKY,
        _SYNCHRONIZED,
        _LOCKED,
        _LOCKED_READ,
        _LOCKED_WRITE,
        _CUSTOM_LOG,
        _ACCESSORS,
        _SUPER_BUILDER,
        _FIELD_DEFAULTS,
        _UTILITY,
        _FIELD_NAME_CONSTANTS,
        _STANDARD_EXCEPTION,
        _DELEGATE,
        _DELEGATE_OLD,
        _EXTENSION_METHOD,
        _JACKSONIZED,
    ] + _LOGGERS.keys(),
    members = _members,
    local_types = {"lombok.val": "final", "lombok.var": "mutable", "lombok.experimental.var": "mutable"},
    helpers = [_HELPER],
    # Lombok takes `onMethod_ = ...` and its kin out of its annotations
    # before javac reads them.
    stripped_elements = ["onMethod_", "onParam_", "onConstructor_"],
    # `@SneakyThrows` on a method of an anonymous or local class, which
    # `members` never sees.
    sneaky_throws_annotations = [_SNEAKY],
)
