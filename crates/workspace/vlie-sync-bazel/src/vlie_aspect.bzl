# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Vlie Bazel aspect for Java, Kotlin, and Android JVM inputs (REQ-9522)."""

_JAVA_RUNTIME_TOOLCHAIN_TYPE = "@bazel_tools//tools/jdk:runtime_toolchain_type"
_JAVA_TOOLCHAIN_TYPE = "@bazel_tools//tools/jdk:toolchain_type"

_VlieAspectInfo = provider(
    doc = "Transitive Vlie target metadata files and materialized compiler inputs.",
    fields = {
        "info_files": "depset of .vlie-target.json files",
        "artifact_files": "depset of generated sources, srcjars, and classpath jars",
    },
)

def _is_main_repo(label):
    repo = getattr(label, "repo_name", None)
    if repo != None:
        return repo == ""
    return label.workspace_name == ""

def _to_list(value):
    if value == None:
        return []
    if hasattr(value, "to_list"):
        return value.to_list()
    return list(value)

def _append_depset_or_files(value, artifact_files, transitive_artifacts):
    if value == None:
        return
    if hasattr(value, "to_list"):
        transitive_artifacts.append(value)
    else:
        artifact_files.extend(list(value))

def _file_info(f):
    return {
        "path": f.path,
        "short_path": f.short_path,
        "is_source": f.is_source,
    }

def _label_str(label):
    return "//{}:{}".format(label.package, label.name)

def _dep_labels(ctx, attr_name):
    if not hasattr(ctx.rule.attr, attr_name):
        return []
    deps = getattr(ctx.rule.attr, attr_name)
    if type(deps) != "list":
        return []
    labels = []
    for dep in deps:
        if hasattr(dep, "label") and _is_main_repo(dep.label):
            labels.append(_label_str(dep.label))
    return labels

def _transitive_aspect_info(ctx):
    transitive_infos = []
    transitive_artifacts = []
    for attr_name in ("deps", "exports", "runtime_deps", "associates"):
        if not hasattr(ctx.rule.attr, attr_name):
            continue
        deps = getattr(ctx.rule.attr, attr_name)
        if type(deps) != "list":
            continue
        for dep in deps:
            if _VlieAspectInfo in dep:
                dep_info = dep[_VlieAspectInfo]
                transitive_infos.append(dep_info.info_files)
                transitive_artifacts.append(dep_info.artifact_files)
    return transitive_infos, transitive_artifacts

def _passthrough(transitive_infos, transitive_artifacts):
    if not transitive_infos and not transitive_artifacts:
        return []
    all_infos = depset(transitive = transitive_infos)
    all_artifacts = depset(transitive = transitive_artifacts)
    return [
        _VlieAspectInfo(
            info_files = all_infos,
            artifact_files = all_artifacts,
        ),
        OutputGroupInfo(
            vlie_info = all_infos,
            vlie_artifacts = all_artifacts,
        ),
    ]

def _java_home(ctx):
    # Prefer the target runtime toolchain (`--java_runtime_version`) over the
    # compilation toolchain's execution JDK (`toolchain_type`).
    if _JAVA_RUNTIME_TOOLCHAIN_TYPE in ctx.toolchains:
        tc = ctx.toolchains[_JAVA_RUNTIME_TOOLCHAIN_TYPE]
        if tc != None:
            runtime = getattr(tc, "java_runtime", None)
            if runtime != None:
                home = getattr(runtime, "java_home", None)
                if home != None:
                    return home
    if _JAVA_TOOLCHAIN_TYPE in ctx.toolchains:
        tc = ctx.toolchains[_JAVA_TOOLCHAIN_TYPE]
        if tc != None:
            java_tc = getattr(tc, "java", None)
            if java_tc != None:
                runtime = getattr(java_tc, "java_runtime", None)
                if runtime != None:
                    return getattr(runtime, "java_home", None)
    return None

def _extract_javac_options(ctx, opts):
    # Matches rules_java's `tokenize_javacopts`: `javac_options` is stored as a
    # preorder depset of shell-escaped option strings whose flattened list must
    # be reversed so target-level overrides win over toolchain defaults.
    if opts == None:
        return [], True
    if hasattr(opts, "to_list"):
        items = list(reversed(opts.to_list()))
    else:
        items = list(opts)
    if hasattr(ctx, "tokenize"):
        return [token for opt in items for token in ctx.tokenize(str(opt))], True
    return [str(opt) for opt in items], False

def _extract_target(target, ctx, propagate):
    if not _is_main_repo(target.label):
        return []

    if propagate:
        transitive_infos, transitive_artifacts = _transitive_aspect_info(ctx)
    else:
        transitive_infos, transitive_artifacts = [], []

    if JavaInfo not in target or ctx.rule.kind in ("java_import", "kt_jvm_import"):
        return _passthrough(transitive_infos, transitive_artifacts) if propagate else []

    java_info = target[JavaInfo]
    is_kotlin = ctx.rule.kind.startswith("kt_jvm_")
    comp_info = java_info.compilation_info

    srcs = []
    generated_srcs = []
    generated_srcjars = []
    artifact_files = []

    if hasattr(ctx.rule.files, "srcs"):
        for f in ctx.rule.files.srcs:
            if f.extension == "srcjar" or f.path.endswith(".srcjar"):
                generated_srcjars.append(_file_info(f))
                artifact_files.append(f)
            elif f.extension == "java" or f.extension == "kt":
                if f.extension == "kt":
                    is_kotlin = True
                if f.is_source:
                    srcs.append(_file_info(f))
                else:
                    generated_srcs.append(_file_info(f))
                    artifact_files.append(f)

    # Annotation processing metadata and generated source jar.
    ap = java_info.annotation_processing
    annotation_processors = []
    processor_classpath = []
    if ap != None and ap.enabled:
        annotation_processors = [str(p) for p in _to_list(ap.processor_classnames)]
        ap_cp = ap.processor_classpath
        processor_classpath = [f.path for f in _to_list(ap_cp)]
        _append_depset_or_files(ap_cp, artifact_files, transitive_artifacts)
        if ap.source_jar != None:
            generated_srcjars.append(_file_info(ap.source_jar))
            artifact_files.append(ap.source_jar)

    # Java outputs: class jars, compile jars, and generated source jars.
    class_jars = []
    compile_jars = []
    seen_srcjar_paths = {s["path"]: True for s in generated_srcjars}
    fallback_srcjars = []
    for out in _to_list(java_info.java_outputs):
        if out.class_jar != None:
            class_jars.append(out.class_jar.path)
            # A source archive may contain Kotlin even when the rule has a
            # custom kind and no direct Kotlin files. Request its outputs
            # so configured action inputs can be materialized. Android
            # rules need them for the same reason, as do rules whose merged
            # providers carry no compilation metadata.
            if (is_kotlin or generated_srcjars or comp_info == None or
                ctx.rule.kind.startswith("android_")):
                artifact_files.append(out.class_jar)
        if out.compile_jar != None:
            compile_jars.append(out.compile_jar.path)
        gen_srcjar = getattr(out, "generated_source_jar", None)
        if gen_srcjar != None and gen_srcjar.path not in seen_srcjar_paths:
            seen_srcjar_paths[gen_srcjar.path] = True
            generated_srcjars.append(_file_info(gen_srcjar))
            artifact_files.append(gen_srcjar)
        for sj in _to_list(getattr(out, "source_jars", None)):
            if sj != None:
                fallback_srcjars.append(sj)
        single_sj = getattr(out, "source_jar", None)
        if single_sj != None:
            fallback_srcjars.append(single_sj)

    # Generating rules without a `srcs` attribute (such as `java_proto_library`
    # or custom `java_common.compile` / `java_common.merge` rules) expose
    # generated Java sources via `java_outputs.source_jars` / `source_jar` or
    # `JavaInfo.source_jars`. When `compilation_info` is absent (for example on
    # `java_proto_library`), only non-source generated srcjars are collected so
    # `exports`-only targets are skipped.
    if not srcs and not generated_srcs and not generated_srcjars:
        for sj in _to_list(getattr(java_info, "source_jars", None)):
            if sj != None:
                fallback_srcjars.append(sj)
        for sj in fallback_srcjars:
            if comp_info == None and sj.is_source:
                continue
            if sj.path not in seen_srcjar_paths:
                seen_srcjar_paths[sj.path] = True
                generated_srcjars.append(_file_info(sj))
                artifact_files.append(sj)

    if not srcs and not generated_srcs and not generated_srcjars:
        return _passthrough(transitive_infos, transitive_artifacts)

    boot_classpath = []
    if comp_info != None:
        compile_cp_files = _to_list(comp_info.compilation_classpath)
        compile_classpath = [f.path for f in compile_cp_files]
        _append_depset_or_files(
            comp_info.compilation_classpath,
            artifact_files,
            transitive_artifacts,
        )
        boot_cp = getattr(comp_info, "boot_classpath", None)
        boot_classpath = [f.path for f in _to_list(boot_cp)]
        _append_depset_or_files(boot_cp, artifact_files, transitive_artifacts)
        javac_options, javac_options_tokenized = _extract_javac_options(
            ctx,
            comp_info.javac_options,
        )
    else:
        own_outputs = {p: True for p in compile_jars + class_jars}
        trans_cp = getattr(java_info, "transitive_compile_time_jars", None)
        compile_classpath = [
            f.path
            for f in _to_list(trans_cp)
            if f.path not in own_outputs
        ]
        _append_depset_or_files(trans_cp, artifact_files, transitive_artifacts)
        javac_options = []
        javac_options_tokenized = True

    info = {
        "label": _label_str(target.label),
        "package": target.label.package,
        "name": target.label.name,
        "kind": ctx.rule.kind,
        "output_root": ctx.bin_dir.path,
        "is_test": ctx.rule.kind.endswith("_test"),
        "is_kotlin": is_kotlin,
        "srcs": srcs,
        "generated_srcs": generated_srcs,
        "generated_srcjars": generated_srcjars,
        "compile_classpath": compile_classpath,
        "boot_classpath": boot_classpath,
        "javac_options": javac_options,
        "javac_options_tokenized": javac_options_tokenized,
        "annotation_processors": annotation_processors,
        "processor_classpath": processor_classpath,
        "class_jars": class_jars,
        "compile_jars": compile_jars,
        "deps": _dep_labels(ctx, "deps") + _dep_labels(ctx, "associates"),
        "exports": _dep_labels(ctx, "exports"),
        "java_home": _java_home(ctx),
    }

    out_file = ctx.actions.declare_file(target.label.name + ".vlie-target.json")
    ctx.actions.write(
        output = out_file,
        content = json.encode(info),
    )

    all_infos = depset([out_file], transitive = transitive_infos)
    all_artifacts = depset(artifact_files, transitive = transitive_artifacts)

    if not propagate:
        return [
            OutputGroupInfo(
                vlie_info = all_infos,
                vlie_artifacts = all_artifacts,
            ),
        ]

    return [
        _VlieAspectInfo(
            info_files = all_infos,
            artifact_files = all_artifacts,
        ),
        OutputGroupInfo(
            vlie_info = all_infos,
            vlie_artifacts = all_artifacts,
        ),
    ]

def _vlie_java_aspect_impl(target, ctx):
    return _extract_target(target, ctx, True)

def _vlie_java_scoped_aspect_impl(target, ctx):
    return _extract_target(target, ctx, False)

_TOOLCHAINS = [
    config_common.toolchain_type(_JAVA_RUNTIME_TOOLCHAIN_TYPE, mandatory = False),
    config_common.toolchain_type(_JAVA_TOOLCHAIN_TYPE, mandatory = False),
]

vlie_java_aspect = aspect(
    implementation = _vlie_java_aspect_impl,
    attr_aspects = ["deps", "exports", "runtime_deps", "associates"],
    toolchains = _TOOLCHAINS,
)

vlie_java_scoped_aspect = aspect(
    implementation = _vlie_java_scoped_aspect_impl,
    attr_aspects = [],
    toolchains = _TOOLCHAINS,
)
