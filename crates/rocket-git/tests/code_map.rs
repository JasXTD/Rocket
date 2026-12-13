mod common;
use common::{Fixture, isolated};
use rocket_git::*;

fn token() -> CancellationToken {
    CancellationToken::new()
}
fn head(f: &Fixture) -> ObjectId {
    ObjectId::parse(String::from_utf8(f.run(&["rev-parse", "HEAD"])).unwrap().trim()).unwrap()
}
/// Each link as `from -> to`, a folder end ending in `/`.
fn pairs(links: &CodeLinks) -> Vec<String> {
    let name = |i: usize| {
        let e = &links.ends[i];
        format!("{}{}", String::from_utf8_lossy(&e.path), if e.folder { "/" } else { "" })
    };
    let mut out: Vec<String> = links.links.iter().map(|l| format!("{} -> {}", name(l.from), name(l.to))).collect();
    out.sort();
    out
}

#[test]
fn same_line_asset_occurrences_remain_distinct_in_both_maps() {
    let f = Fixture::new();
    let html = "\t雪<link rel=stylesheet href='light/theme.css'><link rel=stylesheet href='dark/theme.css'><link rel=stylesheet href='dark/theme.css'>";
    f.write("index.html", html);
    f.write("light/theme.css", "");
    f.write("dark/theme.css", "");
    f.commit("same basename and repeated URL");
    let repo = f.repo();
    let folders = repo.code_links(&head(&f), None, &token()).unwrap();
    let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, package: Some(PackageRef {
        folder: Vec::new(), language: ModuleLanguage::HtmlCss,
    }), ..Default::default() }, &token()).unwrap();
    for index in [&folders.references, &map.modules.as_ref().unwrap().references] {
        let sites = index.for_file(b"index.html").unwrap();
        assert_eq!(sites.len(), 3, "each URL must keep its position on the source line");
        let mut by_column: Vec<_> = sites.iter().map(|site| {
            let (start, end) = site.columns;
            assert_eq!(site.line, 1);
            let url = &html[start as usize..end as usize];
            assert_eq!(url.as_bytes(), site.target.as_ref());
            (start, url)
        }).collect();
        by_column.sort_unstable();
        assert_eq!(by_column.iter().map(|(_, url)| *url).collect::<Vec<_>>(), ["light/theme.css", "dark/theme.css", "dark/theme.css"]);
    }
}

#[test]
fn csharp_usings_open_the_written_target_in_the_selected_commit() {
    isolated("ROCKET_CODE_MAP_TEST", "csharp_usings_open_the_written_target_in_the_selected_commit", || {
        let f = Fixture::new();
        let caller = "app/view/Home.cs";
        let models = "app/models";
        let tools = "app/models/Names.cs";
        let peer = "lib/odd/Tools.cs";
        let rows = [
            "\u{feff}/* 雪 Acme.Models */ global using global::Acme.Models;",
            "using Acme.Models; using Acme.Models;",
            "using static Acme.Models.Tools;",
            "using M = global::Acme.Models;",
            "using Box = Acme.Models.Crate<int>;",
            "using External = Peer.Support.Helper;",
            "using System.Text;", "using static Acme.Models.Missing;",
            "using Wrong = someAssembly::Acme.Models.Tools;",
            "#if false", "using Acme.Models;", "#endif",
            "namespace Acme.Client {",
            "  using Models;", "  using Keyword = global::Acme.Models.@event;",
            "  class Home { string example = \"using Acme.Models;\"; }",
            "}",
            "namespace Acme.Other {",
            "  using static", "    global::Acme.Models.Tools;", "  class Other {}", "}",
        ];
        let before = rows.join("\r\n");
        let after = format!("// moved\n\n{}", rows.join("\n").trim_start_matches('\u{feff}'));
        f.write("app/App.csproj", "<Project />");
        f.write("lib/Lib.csproj", "<Project />");
        f.write("other/Other.csproj", "<Project />");
        f.write("other/source/Extra.cs", "namespace Peer.Support; public class Extra {}");
        f.write(tools, "namespace Acme.Models; public static class Tools {} public class Crate<T> {} public class @event {}");
        f.write("app/models/Crate.cs", "namespace Acme.Models; public class Crate {}");
        f.write(peer, "namespace Peer.Support; public class Helper {}");
        let qualified = "namespace Acme.Extra; class Use { string name = nameof(Acme.Models.Tools) + nameof(Acme.Models.Tools); }";
        f.write("app/view/Use.cs", qualified);
        f.write(caller, &before);
        f.commit("C# directives");
        let old = head(&f);
        f.write(caller, &after);
        f.commit("Move using directives");
        let new = head(&f);
        f.write(caller, "// staged replacement");
        f.run(&["add", "--", caller]);
        std::fs::remove_file(f.repository.join(caller)).unwrap();

        let repo = f.repo();
        for (tip, source, shift) in [(old, before.as_str(), 0), (new, after.as_str(), 2)] {
            let mut folders = repo.code_links(&tip, None, &token()).unwrap();
            let focused = repo.code_links(&tip, Some(&[b"app".to_vec()]), &token()).unwrap();
            assert!(pairs(&focused).contains(&"app/view/ -> lib/odd/".to_owned()));
            folders.merge(focused.clone());
            let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, revision: tip.to_string(),
                package: Some(PackageRef { folder: b"app".to_vec(), language: ModuleLanguage::CSharp }), ..Default::default()
            }, &token()).unwrap();
            let modules = map.modules.as_ref().unwrap();
            for index in [&focused.references, &folders.references, &modules.references] {
                let sites = index.for_file(caller.as_bytes()).expect("committed C# using sites");
                assert_eq!(sites.len(), 10);
                for (row, mark, occurrence, target, kind) in [
                    (1, "global::Acme.Models", 0, models, "global using"),
                    (2, "Acme.Models", 0, models, "using"), (2, "Acme.Models", 1, models, "using"),
                    (3, "Acme.Models.Tools", 0, tools, "using static"), (4, "global::Acme.Models", 0, models, "using"),
                    (5, "Acme.Models.Crate<int>", 0, tools, "using"), (6, "Peer.Support.Helper", 0, peer, "using"),
                    (14, "Models", 0, models, "using"), (15, "global::Acme.Models.@event", 0, tools, "using"),
                    (20, "global::Acme.Models.Tools", 0, tools, "using static"),
                ] {
                    let line = row + shift;
                    let start = source.lines().nth(line as usize - 1).unwrap().match_indices(mark).nth(occurrence).unwrap().0 as u32;
                    let site = sites.iter().find(|s| s.line == line && s.columns.0 == start).expect("exact using operand");
                    assert_eq!((site.target.as_ref(), site.kind, site.columns.1), (target.as_bytes(), kind, start + mark.len() as u32));
                    assert!(index.for_file(target.as_bytes()).unwrap().contains(site));
                }
                let uses = index.for_file(b"app/view/Use.cs").unwrap();
                let columns: Vec<_> = uses.iter().map(|s| {
                    assert_eq!((s.kind, s.line, s.target.as_ref()), ("qualified name", 1, tools.as_bytes()));
                    s.columns
                }).collect();
                let expected: Vec<_> = qualified.match_indices("Acme.Models.Tools").map(|(i, word)| (i as u32, (i + word.len()) as u32)).collect();
                assert_eq!(columns, expected);
                let SearchFileContent::Whole(file) = repo.map_reference_file(&tip, sites.first().unwrap(), &token()).unwrap()
                    else { panic!("small committed C# source") };
                assert_eq!(file.bytes, source.as_bytes());
            }
            for (key, count) in [("Acme.Client", 9), ("Acme.Other", 1), ("Acme.Extra", 2), ("Acme.Models", 11)] {
                let n = map.nodes.iter().position(|n| n.key == format!("module:{key}").as_bytes()).unwrap();
                assert_eq!(modules.reference_sites(n, map.nodes[n].path.as_ref().unwrap()).into_iter().flatten().count(), count, "{key}");
            }
        }
    });
}

#[test]
fn csharp_root_cards_partial_types_and_shadowed_names_stay_distinct() {
    let f = Fixture::new();
    let caller = "src/Calls.cs";
    let body = ["using First;", "using Second;", "using P = First.Parts;", "using N = First.Outer<int>.Inner<string>;",
        "using Missing = First.Outer<int>.Missing;", "using Clash = Twins.Same;", "using static Twins.Same;",
        "namespace App.Client {", "using Wrong = Domain.Item;", "using Right = global::Domain.Item;",
        "class Uses { void M() { using var x = Make(); } }", "}"].join("\r\n");
    f.write("App.csproj", "<Project/>");
    f.write("Mix.cs", "namespace First { public partial class Parts {} public class Outer<T> { public class Inner<U> {} } } namespace Second { public class Two {} }");
    f.write("FirstOnly.cs", "namespace First; public partial class Parts {}");
    f.write("SecondOnly.cs", "namespace Second; public class More {}");
    f.write("Third.cs", "namespace Third; public class Three {}");
    f.write("src/Shadow.cs", "namespace App.Client.Domain; public class Other {}");
    f.write("src/Item.cs", "namespace Domain; public class Item {}");
    f.write("src/Data.cs", "\0using First; namespace Third; class Binary {}");
    for project in ["one", "two"] {
        f.write(&format!("{project}/Lib.csproj"), "<Project/>");
        f.write(&format!("{project}/Same.cs"), "namespace Twins; public class Same {}");
    }
    for little in [true, false] {
        let bom = if little { [0xff, 0xfe] } else { [0xfe, 0xff] };
        let bytes: Vec<_> = bom.into_iter().chain(body.encode_utf16().flat_map(|u| if little { u.to_le_bytes() } else { u.to_be_bytes() })).collect();
        f.write(caller, bytes);
        f.commit(if little { "Little endian C# source" } else { "Big endian C# source" });
        let repo = f.repo();
        let tip = head(&f);
        let mut folders = repo.code_links(&tip, None, &token()).unwrap();
        folders.merge(repo.code_links(&tip, Some(&[Vec::new()]), &token()).unwrap());
        let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, revision: tip.to_string(),
            package: Some(PackageRef { folder: Vec::new(), language: ModuleLanguage::CSharp }), ..Default::default()
        }, &token()).unwrap().modules.unwrap();
        for index in [&folders.references, &map.references] {
            let rows = |path: &[u8]| index.for_node(path).into_iter().flatten().map(|s| s.line).collect::<Vec<_>>();
            assert_eq!(rows(caller.as_bytes()), [1, 2, 3, 4, 10]);
            assert_eq!(rows(b"Mix.cs"), [1, 2, 3, 4]);
            assert_eq!(rows(b"FirstOnly.cs"), [1, 3]);
            assert_eq!(rows(b"SecondOnly.cs"), [2]);
            assert!(rows(b"Third.cs").is_empty());
            assert!(rows(b"src/Data.cs").is_empty());
            let partial = index.for_file(caller.as_bytes()).unwrap().iter().find(|s| s.line == 3).unwrap();
            assert_eq!(partial.target.as_ref(), b".");
            let SearchFileContent::Whole(blob) = repo.map_reference_file(&tip, partial, &token()).unwrap() else { panic!("small C# source") };
            assert_eq!(blob.bytes, body.as_bytes());
        }
    }
}

#[test]
fn csharp_limited_module_catalog_keeps_local_jumps_and_skips_unverified_siblings() {
    let f = Fixture::new();
    f.write("app/App.csproj", "<Project/>");
    f.write("app/Use.cs", "using Local;\nusing T = Peer.Twin;\nclass Use {}");
    f.write("app/local/Own.cs", "namespace Local; public class Own {}");
    // Only the first 128 projects fit the Modules picker. The duplicate owner is last.
    for i in 0..128 {
        let source = if i == 0 || i == 127 { "namespace Peer; public class Twin {}" } else { "namespace Pad; class Other {}" };
        f.write(&format!("p{i:03}/Type.cs"), source);
    }
    f.commit("C# project outside the module catalog");
    let map = f.repo().repository_map(&MapOptions { kind: MapKind::Modules,
        package: Some(PackageRef { folder: b"app".to_vec(), language: ModuleLanguage::CSharp }), ..Default::default()
    }, &token()).unwrap();
    assert_eq!(map.module_packages.iter().filter(|p| p.language == ModuleLanguage::CSharp).count(), 128);
    let modules = map.modules.unwrap();
    let sites = modules.references.for_file(b"app/Use.cs").unwrap();
    assert_eq!(sites.len(), 1);
    assert_eq!(sites.first().unwrap().target.as_ref(), b"app/local");
}

#[test]
fn jvm_import_references_open_the_written_name_in_the_selected_commit() {
    isolated("ROCKET_CODE_MAP_TEST", "jvm_import_references_open_the_written_name_in_the_selected_commit", || {
        let f = Fixture::new();
        let caller = "app/client/Main.java";
        let kotlin = "app/client/Dashboard.kt";
        let panel = "app/api/Panel.java";
        let values = "app/api/Names.kt";
        let helper = "shared/impl/Helper.java";
        let rows = [
            "\u{feff}package demo.client;",
            "/* 雪 demo.api.Panel */ import demo.api.Panel; import demo.api.Panel;",
            "import static demo.api.Panel.VALUE;",
            "import static demo.api.Panel.*;",
            "import demo.api.*;",
            "import peer.helpers.Helper;",
            "import demo.api.NoSuchType;",
            "import java.util.List;",
            "import module java.base;",
            "// import demo.api.Panel;",
            "import demo.api.", "    Panel;",
            "import ambiguous.lib.Twin;", "import ambiguous.lib.*;",
            "class Main { String s = \"import demo.api.Panel;\"; demo.api.Panel p; }",
        ];
        let first = rows.join("\r\n");
        let second = format!("// moved\n\n{}", rows.join("\n").trim_start_matches('\u{feff}'));
        let kt = "package demo.client\nimport demo.api.`display name` as label\nimport demo.api.Panel.Inner\nimport demo.api.overloaded\nval use = label()\n";
        f.write("app/pom.xml", "<project/>");
        f.write("shared/pom.xml", "<project/>");
        f.write(panel, "package demo.api; public class Panel { public static int VALUE; public static class Inner {} }");
        f.write(values, "package demo.api\nfun `display name`() = 1\nfun overloaded(x: Int) = x");
        f.write("app/names/More.kt", "package demo.api\nfun overloaded(x: String) = x");
        f.write("app/client/Other.kt", "package demo.other\nimport demo.api.Panel");
        f.write("app/client/Binary.kt", "\0package demo.client\nimport demo.api.Panel");
        f.write("app/alternate/Extra.kt", "package demo.client\nimport demo.api.Panel as Local");
        for dir in ["first", "second"] {
            f.write(&format!("{dir}/pom.xml"), "<project/>");
            f.write(&format!("{dir}/Twin.java"), "package ambiguous.lib; public class Twin {}");
        }
        // A sibling's longer package name must not hide the importing project's nested type.
        f.write("first/shadow/Inner.java", "package demo.api.Panel; public class Inner {}");
        f.write(helper, "package peer.helpers; public class Helper {}");
        f.write(kotlin, kt);
        f.write(caller, &first);
        f.commit("JVM package imports");
        let old = head(&f);
        f.write(caller, &second);
        f.commit("Move JVM imports");
        let new = head(&f);
        f.write(caller, "class Staged {}");
        f.run(&["add", "--", caller]);
        std::fs::remove_file(f.repository.join(caller)).unwrap();

        let repo = f.repo();
        for (tip, source, shift) in [(old, first.as_str(), 0), (new, second.as_str(), 2)] {
            let mut folders = repo.code_links(&tip, None, &token()).unwrap();
            let focused = repo.code_links(&tip, Some(&[b"app".to_vec()]), &token()).unwrap();
            assert!(focused.references.for_file(helper.as_bytes()).is_some());
            folders.merge(focused);
            let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, revision: tip.to_string(),
                package: Some(PackageRef { folder: b"app".to_vec(), language: ModuleLanguage::Java }), ..Default::default()
            }, &token()).unwrap();
            let modules = map.modules.as_ref().unwrap();
            assert!(modules.unlinked.contains(&(b"app/client/Binary.kt".to_vec(), UnlinkedReason::Binary)));
            let package_sites = |key: &[u8]| {
                let n = map.nodes.iter().position(|n| n.key == key).unwrap();
                modules.reference_sites(n, map.nodes[n].path.as_ref().unwrap()).unwrap().collect::<Vec<_>>()
            };
            let client = package_sites(b"module:demo.client");
            assert_eq!(client.len(), 11);
            assert!(client.iter().any(|s| s.source.as_ref() == b"app/alternate/Extra.kt"));
            let other = package_sites(b"module:demo.other");
            assert_eq!(other.len(), 1);
            assert_eq!(other[0].source.as_ref(), b"app/client/Other.kt");
            for index in [&folders.references, &modules.references] {
                let sites = index.for_file(caller.as_bytes()).expect("committed Java import sites");
                assert_eq!(sites.len(), 8);
                for (row, mark, occurrence, target, kind) in [
                    (2, "demo.api.Panel", 1, panel, "import"), (2, "demo.api.Panel", 2, panel, "import"),
                    (3, "demo.api.Panel.VALUE", 0, panel, "import static"), (4, "demo.api.Panel.*", 0, panel, "import static"),
                    (5, "demo.api.*", 0, "app/api", "import"), (6, "peer.helpers.Helper", 0, helper, "import"),
                    (11, "demo.api.", 0, panel, "import"),
                    (15, "demo.api.Panel", 1, panel, "qualified name"),
                ] {
                    let line = row + shift;
                    let start = source.lines().nth(line as usize - 1).unwrap().match_indices(mark).nth(occurrence).unwrap().0 as u32;
                    let site = sites.iter().find(|s| s.line == line && s.columns.0 == start).expect("exact written occurrence");
                    assert_eq!((site.target.as_ref(), site.kind, site.columns.1), (target.as_bytes(), kind, start + mark.len() as u32));
                    assert!(index.for_file(target.as_bytes()).unwrap().contains(site));
                    assert!(index.for_file(b"app/client").unwrap().contains(site));
                }
                let k_sites = index.for_file(kotlin.as_bytes()).unwrap();
                assert_eq!(k_sites.len(), 2);
                for (site, (target, mark)) in k_sites.iter().zip([(values, "demo.api.`display name`"), (panel, "demo.api.Panel.Inner")]) {
                    let line = kt.lines().nth(site.line as usize - 1).unwrap();
                    assert_eq!((site.target.as_ref(), &line[site.columns.0 as usize..site.columns.1 as usize]), (target.as_bytes(), mark));
                    assert!(index.for_file(b"app/api").unwrap().contains(site));
                }
                let SearchFileContent::Whole(blob) = repo.map_reference_file(&tip, sites.first().unwrap(), &token()).unwrap()
                    else { panic!("small committed Java source") };
                assert_eq!(blob.bytes, source.as_bytes());
            }
        }
    });
}

#[test]
fn root_jvm_wildcards_reach_only_the_declared_packages_file_cards() {
    let f = Fixture::new();
    f.write("pom.xml", "<project/>");
    f.write("Types.kt", "package model\nclass Panel");
    f.write("Names.kt", "package model\nval name = 1");
    f.write("Other.kt", "package other\nclass Other");
    f.write("Default.kt", "fun render() = 1");
    f.write("src/Use.kt", "package client\nimport model.*\nimport render as paint");
    f.write("go.mod", "module demo.test/root\n");
    f.write("root.go", "package root\n");
    f.write("cmd/main.go", "package main\nimport _ \"demo.test/root\"\n");
    f.commit("Two JVM packages and a Go package at the repository root");
    let repo = f.repo();
    let tip = head(&f);
    let mut links = repo.code_links(&tip, None, &token()).unwrap();
    links.merge(repo.code_links(&tip, Some(&[Vec::new()]), &token()).unwrap());
    for path in [b"Types.kt".as_slice(), b"Names.kt"] {
        let sites: Vec<_> = links.references.for_node(path).unwrap().collect();
        assert_eq!(sites.len(), 1);
        assert_eq!((sites[0].source.as_ref(), sites[0].target.as_ref(), sites[0].line), (b"src/Use.kt".as_slice(), b".".as_slice(), 2));
    }
    assert!(links.references.for_node(b"Other.kt").is_none());
    let go: Vec<_> = links.references.for_node(b"root.go").unwrap().collect();
    assert_eq!(go.len(), 1);
    assert_eq!(go[0].source.as_ref(), b"cmd/main.go");
    let default = links.references.for_node(b"Default.kt").unwrap().next().unwrap();
    assert_eq!((default.source.as_ref(), default.line, default.columns), (b"src/Use.kt".as_slice(), 3, (7, 13)));
}

#[test]
fn c_include_references_open_the_written_header_in_the_selected_commit() {
    isolated("ROCKET_CODE_MAP_TEST", "c_include_references_open_the_written_header_in_the_selected_commit", || {
        let f = Fixture::new();
        let caller = "app/main.cpp";
        let api = "app/headers/api/表示.hpp";
        let bridge = "sdk/public/bridge.h";
        let rows = [
            "\u{feff}/* 雪 api/表示.hpp */ # include /* header */ <api/表示.hpp>",
            "#include \\",
            "   \"headers\\api\\表示.hpp\" /* headers\\api\\表示.hpp */",
            "#include /* ../sdk/public/bridge.h */ \"../sdk/public/bridge.h\"",
            "#if 0", "#include \"dead.h\"", "#else",
            "#include \"headers/api/\\", "表示.hpp\"", "#endif",
            "// line comment continues \\", "#include \"dead.h\"",
            "const char *doc = R\"tag(", "#include \"dead.h\"", ")tag\";",
            "#define HEADER \"dead.h\"", "#include HEADER",
            "#include <missing/sdk.h>", "#include \"absent.h\"",
            "#include \"data.inc\"",
        ];
        let first = rows.join("\r\n");
        let second = format!("// moved\n\n{}", rows.join("\n").trim_start_matches('\u{feff}'));
        f.write("app/CMakeLists.txt", "project(app)\n");
        f.write("sdk/CMakeLists.txt", "project(sdk)\n");
        f.write(api, "#pragma once\n");
        f.write(bridge, "int bridge(void);\n");
        f.write("app/dead.h", "/* decoy */\n");
        f.write("app/data.inc", "/* committed include fragment */\n");
        f.write("missing", "unrelated file with the same name as an outside library\n");
        f.write("app/other.c", "#include \"headers/api/表示.hpp\"\n");
        f.write("app/client.mm", "#import <public/bridge.h>\n");
        f.write("app/wrapper.h", "#include_next <public/bridge.h>\n");
        f.write(caller, &first);
        f.commit("Header directives");
        let old = head(&f);
        f.write(caller, &second);
        f.commit("Move includes");
        let new = head(&f);
        f.write(caller, "// staged replacement");
        f.run(&["add", "--", caller]);
        std::fs::remove_file(f.repository.join(caller)).unwrap();

        let repo = f.repo();
        for (tip, source, shift) in [(old, first.as_str(), 0), (new, second.as_str(), 2)] {
            let mut folders = repo.code_links(&tip, None, &token()).unwrap();
            folders.merge(repo.code_links(&tip, Some(&[b"app".to_vec()]), &token()).unwrap());
            let edges = pairs(&folders);
            assert!(edges.contains(&"app/main.cpp -> app/data.inc".to_owned()));
            assert!(!edges.contains(&"app/main.cpp -> missing".to_owned()));
            let modules = repo.repository_map(&MapOptions { revision: tip.to_string(), kind: MapKind::Modules,
                package: Some(PackageRef { folder: b"app".to_vec(), language: ModuleLanguage::C }), ..Default::default()
            }, &token()).unwrap().modules.unwrap();
            for index in [&folders.references, &modules.references] {
                let sites = index.for_file(caller.as_bytes()).expect("committed C++ include locations");
                assert_eq!(sites.len(), 5);
                assert!(index.for_file(b"app/dead.h").is_none());
                assert!(index.for_file(b"missing").is_none());
                for (row, mark, occurrence, target) in [(1, "api/表示.hpp", 1, api), (3, r"headers\api\表示.hpp", 0, api),
                    (4, "../sdk/public/bridge.h", 1, bridge), (8, "headers/api/", 0, api), (20, "data.inc", 0, "app/data.inc")] {
                    let line = row + shift;
                    let text = source.lines().nth(line as usize - 1).unwrap();
                    let start = text.match_indices(mark).nth(occurrence).unwrap().0 as u32;
                    let site = sites.iter().find(|s| s.line == line).unwrap();
                    assert_eq!((site.source.as_ref(), site.target.as_ref(), site.kind, site.columns),
                        (caller.as_bytes(), target.as_bytes(), "#include", (start, start + mark.len() as u32)));
                    assert!(index.for_file(target.as_bytes()).unwrap().contains(site));
                }
                let incoming = index.for_file(api.as_bytes()).unwrap();
                assert_eq!(incoming.len(), 4);
                assert!(incoming.iter().any(|s| s.source.as_ref() == b"app/other.c" && s.line == 1));
                let bridge_sites = index.for_file(bridge.as_bytes()).unwrap();
                assert!(bridge_sites.iter().any(|s| s.source.as_ref() == b"app/client.mm" && s.kind == "#import"));
                assert!(bridge_sites.iter().any(|s| s.source.as_ref() == b"app/wrapper.h" && s.kind == "#include_next"));
                let SearchFileContent::Whole(blob) = repo.map_reference_file(&tip, sites.first().unwrap(), &token()).unwrap()
                    else { panic!("small committed C++ source") };
                assert_eq!(blob.bytes, source.as_bytes());
            }
        }
    });
}

#[test]
fn go_import_references_keep_the_file_and_written_path_in_both_maps() {
    isolated("ROCKET_CODE_MAP_TEST", "go_import_references_keep_the_file_and_written_path_in_both_maps", || {
        let f = Fixture::new();
        let caller = "app/cmd/main.go";
        let peer = "app/cmd/other.go";
        let rows = [
            "\u{feff}package cmd",
            "import (",
            "    /* 雪 */ api \"demo.test/app/lib\"",
            "    _ `demo.test/app/hooks`",
            "    . \"demo.test/shared/codec\"",
            "    \"fmt\"",
            "    \"demo.test/shared/missing\"",
            "    \"demo.test/twin\"",
            ")",
            "import _ \"demo.test/shared\"",
            "import _ \"demo.test/app/tools/gen\"",
            "// import \"demo.test/app/lib\"",
            "var example = `import \"demo.test/app/lib\"`",
        ];
        let old_text = rows.join("\r\n");
        let new_text = format!("// moved\n\n{}", rows.join("\n").trim_start_matches('\u{feff}'));
        f.write("app/go.mod", "module demo.test/app\n");
        f.write("shared/go.mod", "module demo.test/shared\n");
        f.write("shared/shared.go", "package shared\n");
        f.write("app/tools/go.mod", "module demo.test/app/tools\n");
        f.write("app/tools/gen/gen.go", "package gen\n");
        for dir in ["one", "two"] {
            f.write(&format!("{dir}/go.mod"), "module demo.test/twin\n");
            f.write(&format!("{dir}/twin.go"), "package twin\n");
        }
        f.write("shared/codec/codec.go", "package codec\n");
        f.write("app/lib/lib.go", "package lib\n");
        f.write("app/hooks/hooks.go", "package hooks\n");
        f.write("app/cmd/ignored.go", "//go:build ignore\n\npackage main\nimport \"demo.test/app/lib\"\n");
        f.write("app/cmd/main_test.go", "package cmd\nimport \"demo.test/app/lib\"\n");
        f.write(peer, "package cmd\nimport \"demo.test/app/lib\"\n");
        f.write(caller, &old_text);
        f.commit("Go package references");
        let old = head(&f);
        f.write(caller, &new_text);
        f.commit("Move Go imports");
        let new = head(&f);
        f.write(caller, "package staged\n");
        f.run(&["add", "--", caller]);
        std::fs::remove_file(f.repository.join(caller)).unwrap();

        let repo = f.repo();
        for (tip, source, shift) in [(old, old_text.as_str(), 0), (new, new_text.as_str(), 2)] {
            let mut folders = repo.code_links(&tip, None, &token()).unwrap();
            folders.merge(repo.code_links(&tip, Some(&[b"app".to_vec()]), &token()).unwrap());
            assert!(folders.go_files.contains(caller.as_bytes()));
            assert!(folders.go_files.contains(b"app/lib/lib.go".as_slice()));
            assert!(!folders.go_files.contains(b"app/cmd/ignored.go".as_slice()));
            assert!(!folders.go_files.contains(b"app/cmd/main_test.go".as_slice()));
            assert!(folders.links.iter().any(|link| {
                let (from, to) = (&folders.ends[link.from], &folders.ends[link.to]);
                from.go_package && to.go_package && from.path == b"app/cmd" && to.path == b"shared/codec"
            }));
            let modules = repo.repository_map(&MapOptions { revision: tip.to_string(), kind: MapKind::Modules,
                package: Some(PackageRef { folder: b"app".to_vec(), language: ModuleLanguage::Go }), ..Default::default()
            }, &token()).unwrap().modules.unwrap();
            for index in [&folders.references, &modules.references] {
                let sites = index.for_file(caller.as_bytes()).expect("committed Go import sites");
                assert_eq!(sites.len(), 5);
                assert_eq!(index.for_file(b"app/cmd").unwrap().len(), 6);
                let incoming = index.for_file(b"app/lib").unwrap();
                assert_eq!(incoming.len(), 2);
                assert!(incoming.iter().any(|s| s.source.as_ref() == peer.as_bytes() && s.line == 2));
                for (row, spelling, target) in [(3, "demo.test/app/lib", "app/lib"), (4, "demo.test/app/hooks", "app/hooks"),
                    (5, "demo.test/shared/codec", "shared/codec"), (10, "demo.test/shared", "shared"), (11, "demo.test/app/tools/gen", "app/tools/gen")] {
                    let line = row + shift;
                    let text = source.lines().nth(line as usize - 1).unwrap();
                    let start = text.find(spelling).unwrap() as u32;
                    let site = sites.iter().find(|s| s.line == line).unwrap();
                    assert_eq!((site.source.as_ref(), site.target.as_ref(), site.kind, site.columns),
                        (caller.as_bytes(), target.as_bytes(), "import", (start, start + spelling.len() as u32)));
                    assert!(index.for_file(target.as_bytes()).unwrap().contains(site));
                    assert!(index.for_file(b"app/cmd").unwrap().contains(site));
                }
                let SearchFileContent::Whole(file) = repo.map_reference_file(&tip, sites.first().unwrap(), &token()).unwrap()
                    else { panic!("small Go source") };
                assert_eq!(file.bytes, source.as_bytes());
            }
        }
    });
}

#[test]
fn python_import_references_open_the_written_module_in_the_selected_commit() {
    isolated("ROCKET_CODE_MAP_TEST", "python_import_references_open_the_written_module_in_the_selected_commit", || {
        let f = Fixture::new();
        let caller = "src/shop/views/run.py";
        let panel = "src/shop/表示.py";
        let tools = "src/shop/tools/__init__.py";
        let peer = "src/peer/service.py";
        let rows = [
            "\u{feff}import shop.表示 as first, shop.表示 as second",
            "label = '雪'; from ..表示 import Widget as Display",
            "from .. import (",
            "    表示 as view,  # 表示",
            "    tools,",
            ")",
            "from ..tools import VALUE, OTHER as renamed",
            "from ..tools import *",
            "if ready: import shop.tools; from shop import 表示",
            "from ..tools import (",
            "    child as alias,",
            "    VALUE,",
            ")",
            "import shop.\\",
            "    表示 as continued",
            "from peer import service as remote",
            "from absent import name",
            "# import shop.表示",
            "doc = '''from .. import 表示",
            "import shop.tools'''",
            "from ... import invalid",
            "from . import run",
            "import importlib; importlib.import_module('shop.表示')",
            "import twin.items",
            "from .opaque import Thing",
            "import shop.tools.missing",
        ];
        let first = rows.join("\r\n");
        let second = format!("\u{feff}# moved\n\n{}", rows.join("\n").trim_start_matches('\u{feff}'));
        for file in ["src/shop/__init__.py", "src/shop/views/__init__.py", panel, tools, "src/shop/tools/child.py",
            "src/peer/__init__.py", peer, "one/twin/__init__.py", "two/twin/__init__.py", "one/twin/items.py", "two/twin/items.py"] {
            f.write(file, "");
        }
        f.write("driver.py", "from shop import 表示 as panel\nimport twin.items\n");
        f.write("src/shop/views/opaque.py", b"\0opaque source\nimport shop.tools\n");
        f.write(caller, &first);
        f.commit("Python imports");
        let old = head(&f);
        f.write(caller, &second);
        f.commit("Move imports");
        let new = head(&f);
        f.write(caller, "# staged version");
        f.run(&["add", "--", caller]);
        std::fs::remove_file(f.repository.join(caller)).unwrap();

        let repo = f.repo();
        // A repository-root script can import a package below src/. Two independent
        // packages named twin leave the second import unresolved.
        let all = repo.code_links(&old, None, &token()).unwrap();
        let scripts = repo.repository_map(&MapOptions { revision: old.to_string(), kind: MapKind::Modules,
            package: Some(PackageRef { folder: Vec::new(), language: ModuleLanguage::Python }), ..Default::default()
        }, &token()).unwrap().modules.unwrap();
        for index in [&all.references, &scripts.references] {
            let sites = index.for_file(b"driver.py").unwrap();
            assert_eq!(sites.len(), 1);
            let site = sites.first().unwrap();
            assert_eq!((site.target.as_ref(), site.line, site.columns), (panel.as_bytes(), 1, (17, 23)));
        }
        for (tip, source, shift) in [(old, first.as_str(), 0), (new, second.as_str(), 2)] {
            let folders = repo.code_links(&tip, Some(&[b"src/shop".to_vec()]), &token()).unwrap();
            let modules = repo.repository_map(&MapOptions {
                revision: tip.to_string(), kind: MapKind::Modules,
                package: Some(PackageRef { folder: b"src/shop".to_vec(), language: ModuleLanguage::Python }),
                ..Default::default()
            }, &token()).unwrap().modules.unwrap();
            for index in [&folders.references, &modules.references] {
                assert!(index.for_file(b"src/shop/views/opaque.py").is_none());
                let sites = index.for_file(caller.as_bytes()).expect("Python import locations");
                let expected = [
                    (1, "shop.表示", 0, panel, "import"), (1, "shop.表示", 1, panel, "import"),
                    (2, "..表示", 0, panel, "from"), (4, "表示", 0, panel, "from"), (5, "tools", 0, tools, "from"),
                    (7, "..tools", 0, tools, "from"), (8, "..tools", 0, tools, "from"),
                    (9, "shop.tools", 0, tools, "import"), (9, "表示", 0, panel, "from"),
                    (10, "..tools", 0, tools, "from"), (11, "child", 0, "src/shop/tools/child.py", "from"),
                    (15, "表示", 0, panel, "import"), (16, "service", 0, peer, "from"),
                ];
                assert_eq!(sites.len(), expected.len());
                for (row, spelling, occurrence, target, kind) in expected {
                    let line = row + shift;
                    let text = source.lines().nth(line as usize - 1).unwrap();
                    let start = text.match_indices(spelling).nth(occurrence).unwrap().0 as u32;
                    let site = sites.iter().find(|s| s.line == line && s.columns == (start, start + spelling.len() as u32))
                        .unwrap_or_else(|| panic!("missing {spelling} on line {line} at byte {start}"));
                    assert_eq!((site.target.as_ref(), site.kind), (target.as_bytes(), kind));
                    assert!(index.for_file(target.as_bytes()).unwrap().contains(site));
                }
                let SearchFileContent::Whole(blob) = repo.map_reference_file(&tip, sites.first().unwrap(), &token()).unwrap()
                    else { panic!("small Python file") };
                assert_eq!(blob.bytes, source.as_bytes());
            }
        }
    });
}

#[test]
fn javascript_import_sites_follow_the_specifier_in_the_selected_commit() {
    isolated("ROCKET_CODE_MAP_TEST", "javascript_import_sites_follow_the_specifier_in_the_selected_commit", || {
        let f = Fixture::new();
        let caller = "app/src/入口.tsx";
        let target = "app/src/表示.ts";
        let js = "app/src/legacy.cjs";
        let source = [
            "\u{feff}import '@/表示';",
            "import type {",
            "    Model as Shape",
            "} from './表示.js';",
            "export { make as build }",
            "    from '@/表示';",
            "/* 雪 */ const loads = [import('./表示.js'), import('./表示.js')];",
            "import legacy = require('./legacy.cjs');",
            "import '@local/shared/util';",
            "import '../../shared/util.js';",
            "// import './表示.js';",
            "const computed = import('./表示.js' + suffix);",
            "import 'absent-package';",
            "import '../plugin/index.js';",
            "import 'ambiguous-name';",
        ].join("\r\n");
        let common = "/* 文 */ module.exports = { make: require('./表示.js').make };";
        f.write("app/package.json", r#"{"name":"app"}"#);
        f.write("app/tsconfig.json", r#"{"compilerOptions":{"paths":{"@/*":["./src/*"]}}}"#);
        f.write("shared/package.json", r#"{"name":"@local/shared"}"#);
        f.write("shared/util.js", "export const util = 1;");
        f.write("app/plugin/package.json", r#"{"name":"ambiguous-name"}"#);
        f.write("app/plugin/index.js", "export const plugin = 1;");
        f.write("duplicate/package.json", r#"{"name":"ambiguous-name"}"#);
        f.write("duplicate/index.js", "export const other = 1;");
        f.write(caller, &source);
        f.write(js, common);
        f.write("app/src/binary.js", "\0import './表示.js';");
        f.write(target, "export type Model = {}; export function make() {}");
        f.commit("import locations");
        let original = head(&f);
        f.write(caller, format!("// moved\n{source}"));
        f.commit("shift import lines");
        let newer = head(&f);
        f.write(caller, "// staged replacement");
        f.run(&["add", "--", caller]);
        f.write(caller, "// working replacement");
        let repo = f.repo();
        for (tip, shift) in [(original, 0), (newer, 1)] {
            let modules = repo.repository_map(&MapOptions {
                revision: tip.to_string(), kind: MapKind::Modules,
                package: Some(PackageRef { folder: b"app".to_vec(), language: ModuleLanguage::JavaScript }),
                ..Default::default()
            }, &token()).unwrap().modules.unwrap();
            let folders = repo.code_links(&tip, Some(&[b"app".to_vec()]), &token()).unwrap();
            for refs in [&modules.references, &folders.references] {
                let sites = refs.for_file(target.as_bytes()).expect("imports of the TypeScript module");
                let mut actual = Vec::new();
                for r in sites {
                    let (line, number) = if r.source.as_ref() == caller.as_bytes() {
                        let n = r.line - shift;
                        (source.lines().nth(n as usize - 1).unwrap(), n)
                    } else {
                        assert_eq!(r.source.as_ref(), js.as_bytes());
                        assert_eq!(r.line, 1);
                        (common, 0)
                    };
                    let (start, end) = (r.columns.0 as usize, r.columns.1 as usize);
                    actual.push((number, start, &line[start..end], r.kind));
                }
                actual.sort_unstable();
                let line = |n: usize| source.lines().nth(n - 1).unwrap();
                assert_eq!(actual, [
                    (0, common.find("./表示.js").unwrap(), "./表示.js", "require()"),
                    (1, line(1).find("@/表示").unwrap(), "@/表示", "import"),
                    (4, line(4).find("./表示.js").unwrap(), "./表示.js", "import"),
                    (6, line(6).find("@/表示").unwrap(), "@/表示", "export from"),
                    (7, line(7).find("./表示.js").unwrap(), "./表示.js", "import()"),
                    (7, line(7).rfind("./表示.js").unwrap(), "./表示.js", "import()"),
                ]);
                assert!(refs.for_file(js.as_bytes()).unwrap().iter().any(|r| r.source.as_ref() == caller.as_bytes() && r.line == 8 + shift && r.kind == "require()"));
                assert!(refs.for_file(b"absent-package").is_none());
            }
            assert!(folders.references.for_file(b"app/plugin").is_none());
            assert!(folders.references.for_file(b"duplicate").is_none());
            for (path, line) in [(b"shared".as_slice(), 9), (b"shared/util.js".as_slice(), 10), (b"app/plugin/index.js".as_slice(), 14)] {
                let sites = folders.references.for_file(path).expect("cross-project import");
                assert_eq!(sites.len(), 1);
                let r = sites.first().unwrap();
                assert_eq!((r.source.as_ref(), r.line), (caller.as_bytes(), line + shift));
                assert!(folders.references.for_file(caller.as_bytes()).unwrap().contains(r));
            }
        }
    });
}

#[test]
fn rust_module_and_import_sites_follow_the_selected_commit_in_both_maps() {
    isolated("ROCKET_CODE_MAP_TEST", "rust_module_and_import_sites_follow_the_selected_commit_in_both_maps", || {
        let f = Fixture::new();
        let model = "src/資料/型.rs";
        let root = [
            "// mod fake; use crate::model::A;",
            "mod client;",
            "#[path = \"資料/型.rs\"]",
            "pub mod model;",
            "pub mod facade {",
            "    pub(crate) use super::model::{",
            "        A as Renamed,",
            "        B,",
            "    };",
            "}",
            "#[path = \"資料/型.rs\"] mod second_name;",
            "mod ambiguous;",
        ].join("\r\n");
        let client = [
            "use crate::facade::{",
            "    Renamed as Local,",
            "    B,",
            "};",
            "pub use crate::model::*;",
            "use crate::model::NotDeclared;",
            "const EXAMPLE: &str = stringify! { use crate::model::A; };",
            "fn run() { use crate::model::A; }",
            "use crate::model::{self as types};",
        ].join("\n");
        f.write("Cargo.toml", "[package]\nname='rust_sites'\nversion='0.1.0'\n");
        f.write("src/lib.rs", &root);
        f.write("src/client.rs", &client);
        f.write(model, "pub struct A;\npub struct B;\n");
        f.write("src/ambiguous.rs", "pub struct Which;\n");
        // Both conventional paths exist, even though the second exceeds the source-read limit.
        f.write("src/ambiguous/mod.rs", vec![b' '; 1024 * 1024 + 1]);
        f.commit("Original Rust paths");
        let original = head(&f);
        f.write("src/lib.rs", format!("// moved\n{root}"));
        f.write("src/client.rs", format!("// new\n// lines\n{client}"));
        f.commit("Move declarations and imports");
        let newer = head(&f);
        f.write("src/lib.rs", "// staged replacement\n");
        f.run(&["add", "--", "src/lib.rs"]);
        f.write("src/lib.rs", "// different working file\n");
        let repo = f.repo();
        for (tip, root_move, client_move) in [(original, 0, 0), (newer, 1, 2)] {
            let folders = repo.code_links(&tip, None, &token()).unwrap();
            let map = repo.repository_map(&MapOptions {
                revision: tip.as_str().into(), kind: MapKind::Modules, ..Default::default()
            }, &token()).unwrap();
            assert_eq!(map.tip.as_ref(), Some(&tip));
            let module_refs = &map.modules.as_ref().unwrap().references;
            assert_eq!(&folders.references, module_refs);
            assert!(module_refs.for_file(b"src/ambiguous.rs").is_none());
            let sites = module_refs.for_file(model.as_bytes()).expect("references to the Unicode module file");
            let actual: Vec<_> = sites.iter().map(|r| (r.source.as_ref(), r.line, r.kind)).collect();
            assert_eq!(actual, [
                (b"src/client.rs".as_slice(), 2 + client_move, "use"),
                (b"src/client.rs", 3 + client_move, "use"),
                (b"src/client.rs", 5 + client_move, "pub use"),
                (b"src/client.rs", 8 + client_move, "use"),
                (b"src/client.rs", 9 + client_move, "use"),
                (b"src/lib.rs", 4 + root_move, "mod"),
                (b"src/lib.rs", 7 + root_move, "pub(crate) use"),
                (b"src/lib.rs", 8 + root_move, "pub(crate) use"),
                (b"src/lib.rs", 11 + root_move, "mod"),
            ]);
            let mut spellings = Vec::new();
            for site in sites {
                assert!(module_refs.for_file(&site.source).unwrap().contains(site));
                let (text, shift) = if site.source.as_ref() == b"src/client.rs" { (&client, client_move) } else { (&root, root_move) };
                let line = text.lines().nth((site.line - shift - 1) as usize).unwrap();
                spellings.push(&line[site.columns.0 as usize..site.columns.1 as usize]);
            }
            assert_eq!(spellings, ["Renamed", "B", "*", "A", "self", "model", "A", "B", "second_name"]);
        }
    });
}

#[test]
fn rust_glob_uses_open_each_written_occurrence_from_both_files() {
    isolated("ROCKET_CODE_MAP_TEST", "rust_glob_uses_open_each_written_occurrence_from_both_files", || {
        let f = Fixture::new();
        let caller = "src/client.rs";
        let target = "src/model.rs";
        let source = [
            "use crate::prelude::*;",
            "pub fn run() {",
            "    /* 雪 */ let _ = (Widget, Widget);",
            "    let _: Option<Widget> = None;",
            "    let callback = r#type;",
            "    r#type();",
            "    { let r#type = || (); r#type(); }",
            "    { use crate::other::Widget; let _ = Widget; }",
            "    let _ = stringify!(Widget); // Widget",
            "    let _ = \"Widget\";",
            "}",
            "mod child { struct Widget; fn unrelated() { let _ = Widget; } }",
            "mod inner { pub fn scoped() { use crate::prelude::*; let _ = Widget; } }",
            "fn generic<Widget>(arg: Widget) -> Widget { arg }",
            "fn local_item() { let _ = Widget; struct Widget; }",
            "mod ambiguous { use crate::prelude::*; use crate::other::*; fn sample() { let _ = Widget; } }",
            "enum Case { Widget(Widget), Other }",
            "fn match_it(value: Widget) { match value { Widget => { let _ = Widget; } } }",
            "fn pointer() { let _: *const Widget = &Widget; }",
        ].join("\r\n");
        f.write("Cargo.toml", "[package]\nname='globs'\nversion='0.1.0'\n");
        f.write(target, "pub struct Widget; pub fn paint() {}");
        f.write("src/other.rs", "pub struct Widget;");
        f.write("src/prelude.rs", "pub use crate::exports::*;");
        f.write("src/lib.rs", "pub mod client; pub mod model; pub mod other; pub mod prelude;\npub mod exports { pub use crate::model::{Widget, paint as r#type}; }");
        f.write(caller, &source);
        f.commit("A public glob re-exports an alias and a unit struct");
        let older = head(&f);
        f.write(caller, format!("// moved\n{source}"));
        f.commit("Move the glob uses");
        let newer = head(&f);
        f.write(caller, "// staged replacement");
        f.run(&["add", "--", caller]);
        std::fs::remove_file(f.repository.join(caller)).unwrap();
        let repo = f.repo();
        for (tip, shift) in [(older, 0), (newer, 1)] {
            let folders = repo.code_links(&tip, None, &token()).unwrap();
            let modules = repo.repository_map(&MapOptions { revision: tip.as_str().into(), kind: MapKind::Modules, ..Default::default() }, &token()).unwrap();
            for refs in [&folders.references, &modules.modules.as_ref().unwrap().references] {
                for endpoint in [caller, target] {
                    let sites = refs.for_file(endpoint.as_bytes()).unwrap();
                    let actual: Vec<_> = sites.iter().filter(|s| s.kind == "path" && s.source.as_ref() == caller.as_bytes() && s.target.as_ref() == target.as_bytes())
                        .map(|s| (s.line, s.columns)).collect();
                    let expected: Vec<_> = [(3, "Widget", 0), (3, "Widget", 1), (4, "Widget", 0), (5, "r#type", 0), (6, "r#type", 0),
                        (13, "Widget", 0), (17, "Widget", 1), (18, "Widget", 0), (18, "Widget", 1), (18, "Widget", 2),
                        (19, "Widget", 0), (19, "Widget", 1)]
                        .into_iter().map(|(row, word, occurrence)| {
                            let line = source.lines().nth(row - 1).unwrap();
                            let start = line.match_indices(word).nth(occurrence).unwrap().0 as u32;
                            (row as u32 + shift, (start, start + word.len() as u32))
                        }).collect();
                    assert_eq!(actual, expected, "{endpoint}");
                }
            }
        }
    });
}

#[test]
fn rust_qualified_paths_open_the_resolved_name_in_both_maps() {
    isolated("ROCKET_CODE_MAP_TEST", "rust_qualified_paths_open_the_resolved_name_in_both_maps", || {
        let f = Fixture::new();
        let target = "src/模型.rs";
        let caller = "src/client.rs";
        let source = [
            "\u{feff}use crate::r#type as model;",
            "pub fn run() {",
            "    /* 雪 */ model::paint(); model::paint();",
            "    let _: super::facade::",
            "        Visible;",
            "    let _ = crate::r#type::Panel::",
            "        new();",
            "    crate::r#type::",
            "        r#match();",
            "    crate::r#type::Unknown();",
            "    let _ = stringify!(crate::r#type::paint());",
            "    let _ = \"crate::r#type::paint()\"; // model::paint()",
            "    outside::paint();",
            "}",
        ].join("\r\n");
        let root_line = "fn local() { self::r#type::paint(); r#type::paint(); }";
        f.write("Cargo.toml", "[package]\nname='written_paths'\nversion='0.1.0'\n");
        f.write("src/lib.rs", format!("mod client;\n#[path = \"模型.rs\"] pub mod r#type;\npub mod facade {{ pub use crate::r#type::Panel as Visible; }}\n{root_line}\n"));
        f.write(target, "pub struct Panel; impl Panel { pub fn new() -> Self { Self } } pub fn paint() {} pub fn r#match() {}");
        f.write(caller, &source);
        f.commit("Qualified paths");
        let old = head(&f);
        let moved = format!("// moved\n\n{}", source.trim_start_matches('\u{feff}'));
        f.write(caller, &moved);
        f.commit("Move the paths");
        let new = head(&f);
        f.write(caller, "// staged replacement");
        f.run(&["add", "--", caller]);
        std::fs::remove_file(f.repository.join(caller)).unwrap();
        let repo = f.repo();
        for (tip, text, shift) in [(old, &source, 0), (new, &moved, 2)] {
            let folders = repo.code_links(&tip, None, &token()).unwrap();
            assert!(pairs(&folders).contains(&format!("{caller} -> {target}")));
            let map = repo.repository_map(&MapOptions {
                kind: MapKind::Modules, revision: tip.to_string(), ..Default::default()
            }, &token()).unwrap();
            let modules = &map.modules.as_ref().unwrap().references;
            for index in [&folders.references, modules] {
                let incoming = index.for_file(target.as_bytes()).unwrap();
                let outgoing = index.for_file(caller.as_bytes()).unwrap();
                let paths: Vec<_> = outgoing.iter().filter(|r| r.kind == "path" && r.source.as_ref() == caller.as_bytes()).collect();
                assert_eq!(paths.len(), 5, "each written, resolved path gets one location");
                for (site, (row, spelling, occurrence)) in paths.iter().zip([
                    (3, "paint", 0), (3, "paint", 1), (5, "Visible", 0), (6, "Panel", 0), (9, "r#match", 0)
                ]) {
                    let start = text.lines().nth(row - 1 + shift).unwrap().match_indices(spelling).nth(occurrence).unwrap().0;
                    assert_eq!(site.line as usize, row + shift);
                    assert_eq!(site.columns, (start as u32, (start + spelling.len()) as u32));
                    assert!(incoming.contains(*site));
                }
                let from_root: Vec<_> = incoming.iter().filter(|r| r.kind == "path" && r.source.as_ref() == b"src/lib.rs")
                    .map(|r| (r.line, r.columns.0 as usize)).collect();
                assert_eq!(from_root, root_line.match_indices("paint").map(|(i, _)| (4, i)).collect::<Vec<_>>());
                let SearchFileContent::Whole(file) = repo.map_reference_file(&tip, paths[0], &token()).unwrap() else { panic!("small Rust source") };
                assert_eq!(&file.bytes, text.as_bytes());
            }
        }
    });
}

#[test]
fn rust_embedded_files_connect_both_maps_at_the_selected_commit() {
    isolated("ROCKET_CODE_MAP_TEST", "rust_embedded_files_connect_both_maps_at_the_selected_commit", || {
        let f = Fixture::new();
        f.write("Cargo.toml", "[package]\nname='embed_demo'\nversion='0.1.0'\n");
        f.write("src/lib.rs", r##"mod update;
            pub const GUIDE: &str = include_str!("../docs/入門 #1.md");
            pub const RAW: &[u8] = std::include_bytes![r#"../docs/入門 #1.md"#,];
            pub const PICTURE: &[u8] = include_bytes!("../img/planet.bin");
            pub const GENERATED: &str = include_str!(concat!("../", "decoy"));
            const EXAMPLE: &str = stringify!(include_str!("../decoy"));
            // include_bytes!("../decoy");
        "##);
        f.write("src/update.rs", r#"pub const GUIDE: &str = include_str!("../docs/入門 #1.md");"#);
        f.write("docs/入門 #1.md", "guide");
        f.write("img/planet.bin", vec![0xff; 1024 * 1024 + 1]);
        f.write("decoy", "fixture");
        f.commit("Committed assets");
        let tip = head(&f);
        f.write("src/update.rs", r#"include_str!("../untracked")"#);
        f.write("untracked", "working edit");
        let repo = f.repo();
        let all = repo.code_links(&tip, None, &token()).unwrap();
        let expected = ["src/lib.rs -> docs/入門 #1.md", "src/lib.rs -> img/planet.bin", "src/update.rs -> docs/入門 #1.md"];
        assert_eq!(pairs(&all), expected);
        assert!(!all.limited);
        let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, ..Default::default() }, &token()).unwrap();
        let refs = &map.modules.as_ref().unwrap().references;
        assert_eq!(refs, &all.references, "both views must open the same Rust source lines");
        let guide = refs.for_file("docs/入門 #1.md".as_bytes()).unwrap();
        let sites: Vec<_> = guide.iter().map(|r| (r.source.as_ref(), r.line, r.kind)).collect();
        assert_eq!(sites, [(b"src/lib.rs".as_slice(), 2, "include_str!"), (b"src/lib.rs", 3, "include_bytes!"),
            (b"src/update.rs", 1, "include_str!")]);
        assert!(refs.for_file(b"decoy").is_none());
        let mut pairs = Vec::new();
        for edge in map.links.iter().filter(|l| l.kind == MapLinkKind::DependsOn) {
            let path = |i: usize| String::from_utf8_lossy(map.nodes[i].path.as_deref().unwrap());
            let pair = format!("{} -> {}", path(edge.from), path(edge.to));
            if pair == expected[0] {
                assert_eq!(edge.evidence, [b"include_bytes!".to_vec(), b"include_str!".to_vec()]);
            }
            pairs.push(pair);
        }
        pairs.sort();
        assert_eq!(pairs, expected);
        assert!(!map.limited);
    });
}

#[test]
fn web_assets_connect_shared_styles_pages_and_binary_files_from_the_selected_commit() {
    isolated("ROCKET_CODE_MAP_TEST", "web_assets_connect_shared_styles_pages_and_binary_files_from_the_selected_commit", || {
        let f = Fixture::new();
        f.write("pages/index.html", r##"<LINK HREF='../styles/site.css?v=3#main' ReL='alternate stylesheet'>
            <script src="../js/site.js"></script><img src="pictures/%E7%8C%AB.png#two">
            <picture><source srcset="data:image/png;base64,AA 1x, pictures/猫.png 2x, pictures/large.png 3x"></picture>
            <!-- <img src="decoy.png"> --><script>const example = '<img src="decoy.png">'</script>
            <img src="//outside.invalid/decoy.png"><img src="../missing.png">"##);
        f.write("second/about.htm", r#"<link href="site.css" rel="stylesheet"><base href="../styles/">"#);
        f.write("styles/site.css", r##"@import url('theme/a.css?v=2');
            .icon { background: url(../pages/pictures/%E7%8C%AB.png#icon) }
            /* url(decoy.png) */ p::before { content: "url(decoy.png)" }"##);
        f.write("styles/theme/a.css", r#"@font-face{src:URL("../../fonts/font.woff2?#v")}"#);
        for path in ["pages/pictures/猫.png","pages/pictures/large.png","fonts/font.woff2","pages/decoy.png","styles/decoy.png"] {
            f.write(path, b"\0\xffbinary".as_slice());
        }
        f.write("js/site.js", "// helper\n");
        f.write("pages/packed.HTM", b"\0<img src='decoy.png'>".as_slice());
        f.commit("Shared web assets");
        let tip = head(&f);
        f.write("styles/site.css", "body {background:url(local-only.png)}");
        f.write("styles/local-only.png", "local");
        let repo = f.repo();
        let expected = [
            "pages/index.html -> js/site.js", "pages/index.html -> pages/pictures/large.png",
            "pages/index.html -> pages/pictures/猫.png", "pages/index.html -> styles/site.css",
            "second/about.htm -> styles/site.css", "styles/site.css -> pages/pictures/猫.png",
            "styles/site.css -> styles/theme/a.css", "styles/theme/a.css -> fonts/font.woff2",
        ];
        let all = repo.code_links(&tip, None, &token()).unwrap();
        assert_eq!(pairs(&all), expected);
        let selected = repo.code_links(&tip, Some(&[Vec::new()]), &token()).unwrap();
        assert_eq!(pairs(&selected), expected);
        let catalog = repo.repository_map(&MapOptions { kind: MapKind::Code, ..Default::default() }, &token()).unwrap();
        let group = catalog.module_packages.iter().find(|p| p.name.as_slice() == b"HTML / CSS").unwrap();
        assert_eq!(group.files, 5);
        let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, package: Some(group.reference()), ..Default::default() }, &token()).unwrap();
        let mut edges = map.links.iter().filter(|e| e.kind == MapLinkKind::DependsOn).map(|e| {
            let path = |i: usize| String::from_utf8_lossy(map.nodes[i].path.as_deref().unwrap());
            format!("{} -> {}", path(e.from), path(e.to))
        }).collect::<Vec<_>>();
        edges.sort();
        assert_eq!(edges, expected);
        let refs = &map.modules.as_ref().unwrap().references;
        assert_eq!(refs, &all.references);
        let sites: Vec<_> = refs.for_file("pages/pictures/猫.png".as_bytes()).unwrap().iter()
            .map(|r| (r.source.as_ref(), r.line, r.kind)).collect();
        assert_eq!(sites, [(b"pages/index.html".as_slice(), 2, "image"), (b"pages/index.html", 3, "srcset"),
            (b"styles/site.css", 2, "url()")]);
        let mut merged = all;
        merged.merge(selected);
        assert_eq!(&merged.references, refs, "reading a folder again must not duplicate its reference sites");
        assert!(map.modules.unwrap().unlinked.contains(&(b"pages/packed.HTM".to_vec(), UnlinkedReason::Binary)));
    });
}

#[test]
fn web_assets_share_a_budget_across_pages_and_stylesheets() {
    isolated("ROCKET_CODE_MAP_TEST", "web_assets_share_a_budget_across_pages_and_stylesheets", || {
        let f = Fixture::new();
        f.write("a.html", format!("<img src=keep.png>{}", "<img src=missing>".repeat(6500)));
        f.write("b.css", format!("a{{src:url(keep.png)}}{}a{{src:url(late.png)}}", "a{src:url(missing)}".repeat(6500)));
        f.write("keep.png", "keep");
        f.write("late.png", "later");
        f.commit("Bound the shared web asset read");
        let repo = f.repo();
        let all = repo.code_links(&head(&f), None, &token()).unwrap();
        assert!(all.sources_limited && all.limited);
        assert_eq!(pairs(&all), ["a.html -> keep.png", "b.css -> keep.png"]);
        let group = all.packages.into_iter().find(|p| p.language == ModuleLanguage::HtmlCss).unwrap();
        let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, package: Some(group), ..Default::default() }, &token()).unwrap();
        assert!(map.limited);
        assert_eq!(map.links.iter().filter(|l| l.kind == MapLinkKind::DependsOn).count(), 2);
    });
}

#[test]
fn workflow_references_open_the_written_operand_in_the_selected_commit() {
    isolated("ROCKET_CODE_MAP_TEST", "workflow_references_open_the_written_operand_in_the_selected_commit", || {
        let f = Fixture::new();
        let workflow = ".github/workflows/check.yml";
        let rows = [
            "\u{feff}name: Build", "jobs:", "  build:", "    runs-on: ubuntu-latest", "    steps:",
            r#"      - run: 'echo ''雪''; bash "ci/同 一.sh"; bash "ci/同 一.sh"' # ci/同 一.sh"#,
            "      - run: |-", "          echo './test.cjs'", "          node --test \\", "            './test.cjs'",
            "        working-directory: suite",
            "      - run: >-", "          python -I", "          'ci/check.py'",
            r#"      - run: "echo ok\npwsh -File '.\\ci\\build.ps1'""#, "        shell: pwsh",
            "      - uses: './.github/actions/it''s local' # action directory",
            "      - uses: owner/action@v1", "      - run: bash $SCRIPT",
            "  reuse:", "    uses: $/.github/workflows/shared.yaml",
            "  matrix:", "    runs-on: ${{ matrix.os }}", "    steps:", "      - run: |",
            "          bash ./ci/common.sh", "          & './ci/common.sh'",
            "  folded:", "    runs-on: ubuntu-latest", "    steps:", "      - run: >-",
            "          bash 'ci/two", "          words.sh'",
        ];
        let expected = [
            (6, "run", "ci/同 一.sh", "ci/同 一.sh", 0),
            (6, "run", "ci/同 一.sh", "ci/同 一.sh", 1),
            (10, "run", "./test.cjs", "suite/test.cjs", 0),
            (14, "run", "ci/check.py", "ci/check.py", 0),
            (15, "run", r".\\ci\\build.ps1", "ci/build.ps1", 0),
            (17, "uses", "./.github/actions/it''s local", ".github/actions/it's local/action.yaml", 0),
            (21, "uses", "$/.github/workflows/shared.yaml", ".github/workflows/shared.yaml", 0),
            (26, "run", "./ci/common.sh", "ci/common.sh", 0),
            (32, "run", "ci/two", "ci/two words.sh", 0),
        ];
        for &(_, _, _, target, _) in &expected { f.write(target, "# helper\n"); }
        let original = rows.join("\r\n");
        f.write(workflow, &original);
        f.commit("Workflow calls");
        let older = head(&f);
        let revised = original.replace("jobs:\r\n", "# moved\r\njobs:\r\n");
        f.write(workflow, &revised);
        f.commit("Move the workflow calls");
        let newer = head(&f);
        f.write(workflow, "jobs: {}\n");
        f.run(&["add", "--", workflow]);
        f.write(workflow, "# working replacement\n");

        let repo = f.repo();
        let group = b".github/workflows".to_vec();
        for (tip, text, shift) in [(older, original, 0), (newer, revised, 1)] {
            let folders = repo.code_links(&tip, Some(std::slice::from_ref(&group)), &token()).unwrap();
            let map = repo.repository_map(&MapOptions {
                kind: MapKind::Modules, revision: tip.to_string(),
                package: Some(PackageRef { folder: group.clone(), language: ModuleLanguage::GitHubActions }), ..Default::default()
            }, &token()).unwrap();
            let modules = &map.modules.as_ref().unwrap().references;
            let sites = folders.references.for_file(workflow.as_bytes()).expect("workflow source locations");
            assert_eq!(modules.for_file(workflow.as_bytes()), Some(sites));
            assert_eq!(sites.len(), expected.len());
            let opened = repo.map_reference_file(&tip, sites.first().unwrap(), &token()).unwrap();
            let SearchFileContent::Whole(file) = opened else { panic!("small workflow fixture") };
            assert_eq!(file.bytes, text.as_bytes());
            for &(line, kind, spelling, target, occurrence) in &expected {
                let line = line + shift;
                let raw = text.lines().nth(line as usize - 1).unwrap();
                let start = raw.match_indices(spelling).nth(occurrence).unwrap().0 as u32;
                let site = sites.iter().find(|s| s.line == line && s.columns == (start, start + spelling.len() as u32))
                    .unwrap_or_else(|| panic!("missing {spelling} on line {line} at byte {start}"));
                assert_eq!((site.kind, site.target.as_ref()), (kind, target.as_bytes()));
                for index in [&folders.references, modules] { assert!(index.for_file(target.as_bytes()).unwrap().contains(site)); }
            }
        }
    });
}

#[test]
fn workflow_links_use_the_committed_step_directory_and_local_targets() {
    isolated("ROCKET_CODE_MAP_TEST", "workflow_links_use_the_committed_step_directory_and_local_targets", || {
        let f = Fixture::new();
        let workflow = ".github/workflows/build.yml";
        f.write(workflow, r#"
name: Build
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - run: bash check.sh
      - run: |
          printf '%s\n' 'bash decoy.sh'
          node --test "scripts/検査.cjs"
        working-directory: .
      - uses: ./.github/actions/check
      - uses: actions/checkout@v4
        with:
          run: bash decoy.sh
      - run: bash decoy.sh
        working-directory: ${{ matrix.folder }}
      - run: bash ../outside.sh
        working-directory: .
    defaults:
      run:
        working-directory: jobs
  common:
    uses: ./.github/workflows/shared.yaml
  inherited:
    runs-on: ubuntu-latest
    steps:
      - run: ./root-helper.sh
defaults:
  run:
    working-directory: ci
"#);
        f.write(".github/workflows/shared.yaml", "on: workflow_call\njobs: {}\n");
        f.write(".github/actions/check/action.yaml", "name: Local check\n");
        for file in ["jobs/check.sh","ci/root-helper.sh","scripts/検査.cjs","decoy.sh","jobs/decoy.sh","outside.sh"] {
            f.write(file, "# fixture\n");
        }
        f.write("notes.yml", "jobs:\n  fake:\n    steps:\n      - run: bash decoy.sh\n");
        f.commit("Workflow references");
        let tip = head(&f);
        f.write(workflow, "jobs: {}\n");
        f.write("new.sh", "# untracked\n");
        let repo = f.repo();
        let catalog = repo.repository_map(&MapOptions { kind: MapKind::Code, ..Default::default() }, &token()).unwrap();
        assert!(catalog.module_packages.iter().any(|p| p.language == ModuleLanguage::GitHubActions && p.files == 2));
        let all = repo.code_links(&tip, None, &token()).unwrap();
        let expected: Vec<_> = [".github/actions/check/action.yaml",".github/workflows/shared.yaml","ci/root-helper.sh","jobs/check.sh","scripts/検査.cjs"]
            .iter().map(|p| format!("{workflow} -> {p}")).collect();
        assert_eq!(pairs(&all), expected);
        let subset = repo.code_links(&tip, Some(&[b".github/workflows".to_vec()]), &token()).unwrap();
        assert_eq!(pairs(&subset), expected);
        let package = subset.packages.into_iter().find(|p| p.folder.as_slice() == b".github/workflows").unwrap();
        let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, package: Some(package), ..Default::default() }, &token()).unwrap();
        let mut links = map.links.iter().filter(|l| l.kind == MapLinkKind::DependsOn).map(|edge| {
            let path = |i: usize| String::from_utf8_lossy(map.nodes[i].path.as_deref().unwrap());
            format!("{} -> {}", path(edge.from), path(edge.to))
        }).collect::<Vec<_>>();
        links.sort();
        assert_eq!(links, expected);
    });
}

#[test]
fn lua_require_references_follow_the_literal_in_the_selected_commit() {
    isolated("ROCKET_CODE_MAP_TEST", "lua_require_references_follow_the_literal_in_the_selected_commit", || {
        let f = Fixture::new();
        let caller = "run.lua";
        let panel = "ui/面板.lua";
        let old_module = "pkg/entry/init.lua";
        let new_module = "pkg/entry.lua";
        let rows = [
            "\u{feff}print('ui.面板', '雪'); require('ui.面板'); require 'ui.面板' -- ui.面板",
            "local view = require -- ui/面板", "    (", "\t\"ui/面板\"", "    )",
            "local entry = require [==[pkg.entry]==]",
            "local again = require [=[", "pkg.entry]=]",
            "--[=[ require('decoy') ]=]", "local text = [[require 'decoy']]",
            "obj:require('decoy'); obj.require('decoy'); require('decoy' .. suffix)",
            "require 'ambiguous'; require 'outside'; require 'run'",
        ];
        let original = rows.join("\r\n");
        f.write(caller, &original);
        for file in [panel, old_module, "ambiguous.lua", "ambiguous/init.lua", "decoy.lua"] { f.write(file, "return {}\n"); }
        f.write("shadow.lua", "local require = loader\nrequire 'ui.面板'");
        f.commit("Lua require locations");
        let older = head(&f);
        f.run(&["rm", "--", old_module]);
        f.write(new_module, "return {}\n");
        let revised = format!("-- moved\n{}", rows.join("\n").trim_start_matches('\u{feff}'));
        f.write(caller, &revised);
        f.commit("Move the calls and switch the module layout");
        let newer = head(&f);
        f.write(caller, "-- staged replacement\n");
        f.run(&["add", "--", caller]);
        f.write(caller, "-- working replacement\n");

        let repo = f.repo();
        for (tip, source, shift, module) in [(older, original, 0, old_module), (newer, revised, 1, new_module)] {
            let folders = repo.code_links(&tip, None, &token()).unwrap();
            let group = PackageRef { folder: Vec::new(), language: ModuleLanguage::Lua };
            let map = repo.repository_map(&MapOptions {
                kind: MapKind::Modules, revision: tip.to_string(), package: Some(group), ..Default::default()
            }, &token()).unwrap();
            let modules = &map.modules.as_ref().unwrap().references;
            let sites = folders.references.for_file(caller.as_bytes()).expect("Lua require locations");
            assert_eq!(modules.for_file(caller.as_bytes()), Some(sites));
            let opened = repo.map_reference_file(&tip, sites.first().unwrap(), &token()).unwrap();
            let SearchFileContent::Whole(file) = opened else { panic!("small Lua fixture") };
            assert_eq!(file.bytes, source.as_bytes());
            let expected = [(1, "ui.面板", 1, panel), (1, "ui.面板", 2, panel), (4, "ui/面板", 0, panel),
                (6, "pkg.entry", 0, module), (8, "pkg.entry", 0, module)];
            assert_eq!(sites.len(), expected.len());
            for (row, name, occurrence, target) in expected {
                let line = row + shift;
                let text = source.lines().nth(line as usize - 1).unwrap();
                let start = text.match_indices(name).nth(occurrence).unwrap().0 as u32;
                let site = sites.iter().find(|s| s.line == line && s.columns == (start, start + name.len() as u32))
                    .unwrap_or_else(|| panic!("missing {name} on line {line} at byte {start}"));
                assert_eq!((site.kind, site.target.as_ref()), ("require", target.as_bytes()));
                for index in [&folders.references, modules] { assert!(index.for_file(target.as_bytes()).unwrap().contains(site)); }
            }
            for index in [&folders.references, modules] {
                assert!(index.for_file(b"shadow.lua").is_none() && index.for_file(b"decoy.lua").is_none());
            }
        }
    });
}

#[test]
fn lua_links_committed_modules_and_rocket_entries_in_both_maps() {
    isolated("ROCKET_CODE_MAP_TEST", "lua_links_committed_modules_and_rocket_entries_in_both_maps", || {
        let f = Fixture::new();
        f.write("run.lua", r#"local ui = require("ui.面板")
            local lib = require 'lib'
            require("decoy" .. suffix)
            -- require("decoy")
            local text = [=[require("decoy")]=]
            object:require("decoy")
            require("ambiguous")
            require("plugin.main")
            require("other.main")"#);
        for path in ["ui/面板.lua", "lib/init.lua", "decoy.lua", "ambiguous.lua", "ambiguous/init.lua"] {
            f.write(path, "return {}\n");
        }
        f.write("plugin/integration.json", include_str!("../../rocket-integrations/examples/jira/integration.json"));
        f.write("plugin/main.lua", r#"require("decoy")"#);
        f.write("other/integration.json", r#"{"api":2}"#);
        f.write("other/main.lua", "return require 'lib'");
        f.commit("Lua module and integration fixtures");
        let tip = head(&f);
        f.write("run.lua", "require('untracked')\n");
        f.write("untracked.lua", "return 2");
        let repo = f.repo();
        let catalog = repo.repository_map(&MapOptions { kind: MapKind::Code, ..Default::default() }, &token()).unwrap();
        let groups: Vec<_> = catalog.module_packages.iter().filter(|p| p.language == ModuleLanguage::Lua)
            .map(|p| (p.folder.as_slice(), p.files)).collect();
        assert_eq!(groups, [(b"".as_slice(), 7), (b"plugin".as_slice(), 1)]);
        let all = repo.code_links(&tip, None, &token()).unwrap();
        let expected = ["other/main.lua -> lib/init.lua", "plugin/integration.json -> plugin/main.lua",
            "run.lua -> lib/init.lua", "run.lua -> other/main.lua", "run.lua -> ui/面板.lua"];
        assert_eq!(pairs(&all), expected);
        assert!(all.references.for_file(b"plugin/main.lua").is_none());
        let mut module_links = Vec::new();
        for package in all.packages {
            let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, package: Some(package), ..Default::default() }, &token()).unwrap();
            assert_eq!(map.module_packages.iter().find(|p| p.folder.as_slice() == b"plugin").unwrap().files, 1);
            assert!(map.modules.as_ref().unwrap().references.for_file(b"plugin/main.lua").is_none());
            for edge in map.links.iter().filter(|e| e.kind == MapLinkKind::DependsOn) {
                let path = |i: usize| String::from_utf8_lossy(map.nodes[i].path.as_deref().unwrap());
                module_links.push(format!("{} -> {}", path(edge.from), path(edge.to)));
            }
        }
        module_links.sort();
        assert_eq!(module_links, expected);
        let stopped = token();
        stopped.cancel();
        assert!(matches!(repo.code_links(&tip, None, &stopped), Err(Error::Cancelled)));
    });
}

#[test]
fn lua_respects_binary_targets_entry_limits_and_partial_reads() {
    isolated("ROCKET_CODE_MAP_TEST", "lua_respects_binary_targets_entry_limits_and_partial_reads", || {
        let f = Fixture::new();
        let manifest = include_str!("../../rocket-integrations/examples/repository/integration.json");
        f.write("plugin/integration.json", manifest);
        f.write("plugin/main.lua", " ".repeat(64 * 1024 + 1));
        f.write("binary.lua", b"\x1bLua\0require('real')".as_slice());
        f.write("indirect.lua", "require 'binary'");
        f.write("real.lua", "return 1");
        f.write("many.lua", "require('real')\n".repeat(12_001));
        f.commit("Bounded Lua reads");
        let tip = head(&f);
        let repo = f.repo();
        let all = repo.code_links(&tip, None, &token()).unwrap();
        assert!(all.limited && all.sources_limited);
        assert_eq!(pairs(&all), ["many.lua -> real.lua"]);
        assert!(all.references.limited && all.references.for_file(b"binary.lua").is_none());
        let sites = all.references.for_file(b"real.lua").unwrap();
        // The first of the 12,000 require calls examined targets the unreadable binary.
        assert_eq!(sites.len(), 11_999);
        assert_eq!(sites.last().unwrap().line, 11_999);
        let package = all.packages.into_iter().find(|p| p.folder.is_empty() && p.language == ModuleLanguage::Lua).unwrap();
        let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, package: Some(package), ..Default::default() }, &token()).unwrap();
        assert!(map.limited);
        let details = map.modules.unwrap();
        assert!(details.unlinked.contains(&(b"binary.lua".to_vec(), UnlinkedReason::Binary)));
        assert!(details.references.limited);
        assert_eq!(details.references.for_file(b"real.lua"), Some(sites));
    });
}

#[test]
fn native_bridges_follow_the_selected_build_and_committed_symbols() {
    isolated("ROCKET_CODE_MAP_TEST", "native_bridges_follow_the_selected_build_and_committed_symbols", || {
        let f = Fixture::new();
        f.write("crates/spell/Cargo.toml", "[package]\nname='spell'\n");
        f.write("crates/spell/build.rs", include_str!("../../rocket-spell/build.rs"));
        f.write("tools/build-objc.rs", include_str!("../../../tools/build-objc.rs"));
        f.write("crates/spell/src/lib.rs", "mod macos;");
        f.write("crates/spell/src/macos.rs", include_str!("../../rocket-spell/src/macos.rs"));
        f.write("crates/spell/src/macos.m", include_str!("../../rocket-spell/src/macos.m"));
        f.write("bindings/Cargo.toml", "[package]\nname='bindings'\n");
        f.write("bindings/build.rs", r#"
            fn unused() { cc::Build::new().file("src/native/decoy.c").compile("decoy"); }
            fn main() {
                stringify!(cc::Build::new().file("src/native/decoy.c").compile("decoy"));
                cc::Build::new().file("src/native/介面.mm").file("src/native/other.c").compile("bridge");
            }"#);
        f.write("bindings/src/lib.rs", "mod ffi; pub fn read() { unsafe { ffi::local() } }");
        f.write("bindings/src/ffi.rs", r#"unsafe extern "C" {
            #[link_name = "shared_name"] pub fn local();
            fn internal(); fn prototype(); fn mangled(); fn duplicate(); fn only_elsewhere();
            fn inherited_static(); fn cpp_block(); fn inline_only();
        }
        #[link(name = "an_external_library")] unsafe extern "C" { fn wrong_library(); }
        "#);
        f.write("bindings/src/native/介面.mm", r#"#import "標頭.h"
#import <AppKit/AppKit.h>
extern "C" { void shared_name() {} void duplicate() {} static void internal() {} }
extern "C" { extern "C++" { void cpp_block() {} } }
extern "C" void prototype();
void mangled() {}
void wrong_library() {}
"#);
        f.write("bindings/src/native/標頭.h", "#include <stdint.h>\n");
        f.write("bindings/src/native/other.c", "void duplicate() {} void wrong_library() {} static void inherited_static(void); void inherited_static(void) {} inline void inline_only() {}");
        f.write("bindings/src/native/decoy.c", "void shared_name() {}");
        f.write("crates/spell/src/decoy.m", "void shared_name() {} void only_elsewhere() {}");
        f.commit("native targets and framework imports");
        let tip = head(&f);
        f.write("bindings/src/native/介面.mm", "// unsaved edits must survive\n");
        let repo = f.repo();
        let links = repo.code_links(&tip, None, &token()).unwrap();
        let symbols = |from: &str, to: &str| links.links.iter().find(|l|
            links.ends[l.from].path == from.as_bytes() && links.ends[l.to].path == to.as_bytes()).map(|l| &l.names);
        assert!(symbols("crates/spell/src/macos.rs", "crates/spell/src/macos.m").is_some_and(|n| n.iter().any(|s| s == "rocket_spell_check")), "missing Rocket spelling bridge");
        let spell = include_str!("../../rocket-spell/src/macos.rs");
        let spell_sites = links.references.for_file(b"crates/spell/src/macos.m").expect("Rust sites for the spelling implementation");
        let check: Vec<_> = spell_sites.iter().filter(|s| s.source.as_ref() == b"crates/spell/src/macos.rs")
            .filter(|s| &spell.lines().nth(s.line as usize - 1).unwrap()[s.columns.0 as usize..s.columns.1 as usize] == "rocket_spell_check")
            .map(|s| (s.line, s.kind)).collect();
        let row = |prefix: &str| spell.lines().position(|s| s.trim_start().starts_with(prefix)).unwrap() as u32 + 1;
        assert_eq!(check, [(row("fn rocket_spell_check("), "extern fn"), (row("rocket_spell_check("), "native call")]);
        for from in ["bindings/src/lib.rs", "bindings/src/ffi.rs"] {
            assert_eq!(symbols(from, "bindings/src/native/介面.mm").unwrap(), &["shared_name"]);
            assert!(symbols(from, "bindings/src/native/other.c").is_none());
            assert!(symbols(from, "crates/spell/src/decoy.m").is_none());
        }
        assert!(symbols("bindings/src/native/介面.mm", "bindings/src/native/標頭.h").is_some());
        let partial = repo.code_links(&tip, Some(&[b"bindings".to_vec()]), &token()).unwrap();
        assert!(pairs(&partial).contains(&"bindings/src/lib.rs -> bindings/src/native/介面.mm".to_owned()));
        let stopped = token();
        stopped.cancel();
        assert!(matches!(repo.code_links(&tip, None, &stopped), Err(Error::Cancelled)));
    });
}

#[test]
fn native_reference_sites_follow_rust_bindings_and_the_selected_build() {
    isolated("ROCKET_CODE_MAP_TEST", "native_reference_sites_follow_rust_bindings_and_the_selected_build", || {
        let f = Fixture::new();
        f.write("Cargo.toml", "[package]\nname='bridge'\n");
        let build = "fn main() { cc::Build::new().file(\"one.c\").compile(\"bridge\"); }";
        f.write("build.rs", build);
        for file in ["one.c", "two.c"] { f.write(file, "void native_read(void) {}"); }
        let decl = ["\u{feff}unsafe extern \"C\" {", "    #[link_name = \"native_read\"] pub fn", "        r#type();", "}",
            "pub fn direct() { unsafe { r#type(); } }"].join("\r\n");
        let written = ["mod ffi;", "use ffi::r#type as read;", "pub fn run() { unsafe {",
            "    /* 雪 */ ffi::r#type(); ffi::r#type();", "    crate::ffi::", "        r#type();", "    read();",
            "    { use crate::ffi as inner; inner::r#type(); }", "    { use crate::ffi::*; r#type(); }",
            "    let _ptr = ffi::r#type; stringify!(ffi::r#type(); read());", "    { let read = || (); read(); }",
            "    { read(); fn read() {} }", "    read();", "} }", "fn parameter(read: fn()) { read(); }",
            "struct Obj; impl Obj { fn read(&self) {} } fn method(o: Obj) { o.read(); }",
            "macro_rules! decoy { () => { ffi::r#type() } }",
            "mod sdk { use crate::ffi::*; #[link(name=\"system\")] unsafe extern \"C\" { fn r#type(); }",
            "    pub fn external() { unsafe { r#type(); } } }",
            "mod abi { use crate::ffi::*; unsafe extern \"system\" { fn r#type(); }",
            "    pub fn external() { unsafe { r#type(); } } }"].join("\r\n");
        f.write("src/ffi.rs", &decl);
        f.write("src/lib.rs", &written);
        f.commit("Bind the first native source");
        let older = head(&f);
        let moved = format!("// moved\n\n{written}");
        f.write("src/lib.rs", &moved);
        f.write("build.rs", build.replace("one.c", "two.c"));
        f.commit("Move calls and select the other native source");
        let newer = head(&f);
        f.write("src/lib.rs", "// staged replacement");
        f.run(&["add", "--", "src/lib.rs"]);
        std::fs::remove_file(f.repository.join("src/lib.rs")).unwrap();
        let repo = f.repo();
        for (tip, caller, shift, target, unused) in [(older, &written, 0, "one.c", "two.c"), (newer, &moved, 2, "two.c", "one.c")] {
            let links = repo.code_links(&tip, None, &token()).unwrap();
            let incoming = links.references.for_file(target.as_bytes()).expect("native selection opens the Rust locations");
            assert!(links.references.for_file(unused.as_bytes()).is_none());
            let sites: Vec<_> = incoming.iter().filter(|s| s.target.as_ref() == target.as_bytes()).collect();
            let expected = [
                ("src/ffi.rs", 3, "extern fn", "r#type", 0), ("src/ffi.rs", 5, "native call", "r#type", 0),
                ("src/lib.rs", 4 + shift, "native call", "r#type", 0), ("src/lib.rs", 4 + shift, "native call", "r#type", 1),
                ("src/lib.rs", 6 + shift, "native call", "r#type", 0), ("src/lib.rs", 7 + shift, "native call", "read", 0),
                ("src/lib.rs", 8 + shift, "native call", "r#type", 0), ("src/lib.rs", 9 + shift, "native call", "r#type", 0),
                ("src/lib.rs", 13 + shift, "native call", "read", 0),
            ];
            assert_eq!(sites.len(), expected.len(), "{sites:#?}");
            for (site, (source, row, kind, name, occurrence)) in sites.iter().zip(expected) {
                let text = if source == "src/ffi.rs" { &decl } else { caller };
                let col = text.lines().nth(row - 1).unwrap().match_indices(name).nth(occurrence).unwrap().0;
                assert_eq!((site.source.as_ref(), site.line, site.kind, site.columns),
                    (source.as_bytes(), row as u32, kind, (col as u32, (col + name.len()) as u32)));
                assert!(links.references.for_file(source.as_bytes()).unwrap().contains(site));
            }
            let SearchFileContent::Whole(file) = repo.map_reference_file(&tip, sites.last().unwrap(), &token()).unwrap() else { panic!("small Rust caller") };
            assert_eq!(&file.bytes, caller.as_bytes());
        }
    });
}

#[test]
fn native_builds_respect_manifest_selection_and_incomplete_sources() {
    isolated("ROCKET_CODE_MAP_TEST", "native_builds_respect_manifest_selection_and_incomplete_sources", || {
        let f = Fixture::new();
        let build = r#"fn main() { cc::Build::new().file("native.c").compile("example"); }"#;
        let rust = r#"unsafe extern "C" { fn example(); }"#;
        for (folder, setting) in [("custom", "build='tools/custom.rs'"), ("disabled", "build=false"), ("partial", "")] {
            f.write(&format!("{folder}/Cargo.toml"), format!("[package]\nname='{folder}'\n{setting}\n"));
            f.write(&format!("{folder}/src/lib.rs"), rust);
            f.write(&format!("{folder}/native.c"), "int example(void) { return 7; }");
            f.write(&format!("{folder}/build.rs"), build);
        }
        f.write("custom/build.rs", r#"fn main() { cc::Build::new().file("decoy.c").compile("wrong"); }"#);
        f.write("custom/decoy.c", "int example(void) { return 1; }");
        f.write("custom/tools/custom.rs", build);
        f.write("partial/build.rs", r#"fn main() { cc::Build::new().file("native.c").file("large.c").compile("example"); }"#);
        f.write("partial/large.c", " ".repeat(1024 * 1024 + 1));
        f.commit("native build choices");
        let repo = f.repo();
        let links = repo.code_links(&head(&f), None, &token()).unwrap();
        assert!(links.limited && links.sources_limited);
        let native: Vec<_> = pairs(&links).into_iter().filter(|p| p.ends_with(".c")).collect();
        assert_eq!(native, ["custom/src/lib.rs -> custom/native.c"]);
    });
}

#[test]
fn shell_load_references_open_the_path_in_the_selected_commit() {
    isolated("ROCKET_CODE_MAP_TEST", "shell_load_references_open_the_path_in_the_selected_commit", || {
        let f = Fixture::new();
        let ps = [
            r"using module .\local.psd1",
            r#"Write-Output '雪'; . "$PSScriptRoot\補 助.ps1"; . "$PSScriptRoot\補 助.ps1""#,
            r#"& (Join-Path -Path "${PSScriptRoot}" `"#,
            "    -ChildPath '補 助.ps1')",
            "Import-Module -Force `",
            r#"  -Name "${PSScriptRoot}\..\shared\extra.psm1""#,
            "$sample = @'", ". './ghost.ps1'", "'@", r#". "$env:HOME/ghost.ps1""#, ". './ambiguous.ps1'",
        ].join("\r\n");
        let sh = [
            r#"here=$(dirname "$0")"#,
            r#"source "$here/補 助.sh"; . "$here/補 助.sh""#,
            "source \\",
            r#"    "${BASH_SOURCE[0]%/*}/補 助.sh""#,
            r#". "${BASH_SOURCE[0]%/*}/../shared/environment""#,
            "cat <<'EXAMPLE'", "source ./ghost.sh", "EXAMPLE", "source ./ambiguous.sh", r#"source "$missing/ghost.sh""#,
        ].join("\n");
        let utf16 = |s: &str, little: bool| -> Vec<u8> {
            let bom = if little { [0xff, 0xfe] } else { [0xfe, 0xff] };
            bom.into_iter().chain(s.encode_utf16().flat_map(|c| if little { c.to_le_bytes() } else { c.to_be_bytes() })).collect()
        };
        for path in ["tools/補 助.ps1", "tools/補 助.sh", "tools/local.psd1", "shared/extra.psm1", "shared/environment",
            "tools/ghost.ps1", "tools/ghost.sh", "tools/ambiguous.ps1", "ambiguous.ps1", "tools/ambiguous.sh", "ambiguous.sh"] {
            f.write(path, "# fixture\n");
        }
        let ps_path = "tools/build.ps1";
        let sh_path = "tools/build.sh";
        let bom_path = "tools/utf8.ps1";
        let bom_line = "\u{feff}Write-Output '雪';\t&\"$PSScriptRoot\\補 助.ps1\"";
        f.write(bom_path, bom_line);
        f.write(ps_path, utf16(&ps, true));
        f.write(sh_path, &sh);
        f.commit("script loads");
        let original = head(&f);
        f.write(ps_path, utf16(&format!("# moved\r\n{ps}"), false));
        f.write(sh_path, format!("# moved\n{sh}"));
        f.commit("move script loads");
        let newer = head(&f);
        for path in [ps_path, sh_path] {
            f.write(path, "# staged replacement");
            f.run(&["add", "--", path]);
            f.write(path, "# working replacement");
        }
        let repo = f.repo();
        for (tip, shift) in [(original, 0), (newer, 1)] {
            let folders = repo.code_links(&tip, Some(&[b"tools".to_vec()]), &token()).unwrap();
            for (lang, caller, source, expected) in [
                (ModuleLanguage::PowerShell, ps_path, &ps, vec![
                    (1, "using module", r".\local.psd1", "tools/local.psd1", 0),
                    (2, ".", r"$PSScriptRoot\補 助.ps1", "tools/補 助.ps1", 0),
                    (2, ".", r"$PSScriptRoot\補 助.ps1", "tools/補 助.ps1", 1),
                    (4, "&", "補 助.ps1", "tools/補 助.ps1", 0),
                    (6, "Import-Module", r"${PSScriptRoot}\..\shared\extra.psm1", "shared/extra.psm1", 0),
                ]),
                (ModuleLanguage::Bash, sh_path, &sh, vec![
                    (2, "source", "$here/補 助.sh", "tools/補 助.sh", 0),
                    (2, ".", "$here/補 助.sh", "tools/補 助.sh", 1),
                    (4, "source", "${BASH_SOURCE[0]%/*}/補 助.sh", "tools/補 助.sh", 0),
                    (5, ".", "${BASH_SOURCE[0]%/*}/../shared/environment", "shared/environment", 0),
                ]),
            ] {
                let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, revision: tip.to_string(),
                    package: Some(PackageRef { folder: b"tools".to_vec(), language: lang }), ..Default::default() }, &token()).unwrap();
                let modules = &map.modules.as_ref().unwrap().references;
                if lang == ModuleLanguage::PowerShell {
                    let spelling = r"$PSScriptRoot\補 助.ps1";
                    let start = bom_line.find(spelling).unwrap() as u32;
                    for index in [&folders.references, modules] {
                        let sites = index.for_file(bom_path.as_bytes()).unwrap();
                        assert_eq!(sites.len(), 1);
                        let site = sites.first().unwrap();
                        assert_eq!((site.line, site.columns, site.kind), (1, (start, start + spelling.len() as u32), "&"));
                        assert_eq!(site.target.as_ref(), "tools/補 助.ps1".as_bytes());
                    }
                }
                let sites = folders.references.for_file(caller.as_bytes()).expect("script load locations");
                assert_eq!(modules.for_file(caller.as_bytes()), Some(sites));
                assert_eq!(sites.len(), expected.len());
                let shown = repo.map_reference_file(&tip, sites.first().unwrap(), &token()).unwrap();
                let SearchFileContent::Whole(file) = shown else { panic!("small script fixture") };
                assert_eq!(file.kind, HistoricalFileKind::Text);
                let shown = std::str::from_utf8(&file.bytes).unwrap();
                assert_eq!(shown.lines().skip(shift as usize).collect::<Vec<_>>(), source.lines().collect::<Vec<_>>());
                for (n, kind, spelling, target, occurrence) in expected {
                    let row = source.lines().nth(n as usize - 1).unwrap();
                    let start = row.match_indices(spelling).nth(occurrence).unwrap().0 as u32;
                    let site = sites.iter().find(|r| r.line == n + shift && r.columns == (start, start + spelling.len() as u32)).unwrap();
                    assert_eq!((site.kind, site.target.as_ref()), (kind, target.as_bytes()));
                    for index in [&folders.references, modules] {
                        assert!(index.for_file(target.as_bytes()).unwrap().contains(site));
                    }
                }
            }
        }
    });
}

#[test]
fn script_loads_link_only_committed_helpers_in_both_maps() {
    isolated("ROCKET_CODE_MAP_TEST", "script_loads_link_only_committed_helpers_in_both_maps", || {
        let f = Fixture::new();
        let ps = ". (Join-Path $PSScriptRoot 'lib/補 助.ps1')\r\nImport-Module \"$PSScriptRoot/../shared/module.psm1\"\r\n";
        let utf16: Vec<_> = [0xff, 0xfe].into_iter().chain(ps.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        f.write("tools/build.ps1", utf16);
        f.write("tools/lib/補 助.ps1", "# committed helper\n");
        f.write("shared/module.psm1", "# committed module\n");
        f.write("tools/build.sh", "root=$(cd \"$(dirname \"$0\")/..\" && pwd -P)\nsource \"$root/shared/helper.bash\"\n. './lib/local.sh'\n");
        f.write("tools/lib/local.sh", "# committed script\n");
        f.write("shared/helper.bash", "# committed shell helper\n");
        f.commit("script loads");
        let tip = head(&f);
        f.write("tools/build.ps1", ". \"$PSScriptRoot/untracked.ps1\"\n");
        f.write("tools/untracked.ps1", "# local only\n");
        let repo = f.repo();
        let all = repo.code_links(&tip, None, &token()).unwrap();
        let paths = pairs(&all);
        assert_eq!(paths, [
            "tools/build.ps1 -> shared/module.psm1", "tools/build.ps1 -> tools/lib/補 助.ps1",
            "tools/build.sh -> shared/helper.bash", "tools/build.sh -> tools/lib/local.sh",
        ]);
        let subset = repo.code_links(&tip, Some(&[b"tools".to_vec()]), &token()).unwrap();
        assert_eq!(paths, pairs(&subset));
        assert_eq!(subset.packages.len(), 2);
        for package in subset.packages {
            let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, package: Some(package), ..Default::default() }, &token()).unwrap();
            let edges: Vec<_> = map.links.iter().filter(|e| e.kind == MapLinkKind::DependsOn).collect();
            assert_eq!(edges.len(), 1);
            let e = edges[0];
            let ps = map.nodes[e.from].path.as_deref() == Some(b"tools/build.ps1");
            let helper: &[u8] = if ps { "tools/lib/補 助.ps1".as_bytes() } else { b"tools/lib/local.sh" };
            assert_eq!(map.nodes[e.to].path.as_deref(), Some(helper));
            let outside = &map.modules.as_ref().unwrap().outside[&e.from];
            assert_eq!(outside, &[if ps { b"shared/module.psm1".to_vec() } else { b"shared/helper.bash".to_vec() }]);
        }
        let cancelled = token();
        cancelled.cancel();
        assert!(matches!(repo.code_links(&tip, None, &cancelled), Err(Error::Cancelled)));
    });
}

#[test]
fn script_load_budget_preserves_known_edges_and_marks_partial_reads() {
    isolated("ROCKET_CODE_MAP_TEST", "script_load_budget_preserves_known_edges_and_marks_partial_reads", || {
        let f = Fixture::new();
        f.write("ci/main.sh", "source ./helper.sh\n".repeat(13_000));
        f.write("ci/helper.sh", "# helper\n");
        f.commit("repeated loads");
        let repo = f.repo();
        let tip = head(&f);
        let mut all = repo.code_links(&tip, None, &token()).unwrap();
        let partial = repo.code_links(&tip, Some(&[b"ci".to_vec()]), &token()).unwrap();
        assert!(partial.sources_limited);
        all.merge(partial);
        assert!(all.limited && all.sources_limited);
        assert_eq!(pairs(&all), ["ci/main.sh -> ci/helper.sh"]);
        assert!(all.references.limited);
        let sites = all.references.for_file(b"ci/helper.sh").unwrap();
        assert_eq!(sites.len(), 12_000);
        assert_eq!(sites.last().unwrap().line, 12_000);
        let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, ..Default::default() }, &token()).unwrap();
        assert!(map.limited);
        let refs = &map.modules.as_ref().unwrap().references;
        assert!(refs.limited);
        assert_eq!(refs.for_file(b"ci/helper.sh"), Some(sites));
        assert_eq!(map.links.iter().filter(|e| e.kind == MapLinkKind::DependsOn).count(), 1);
    });
}

#[test]
fn empty_packages_are_bounded_and_can_be_read_later() {
    isolated("ROCKET_CODE_MAP_TEST", "empty_packages_are_bounded_and_can_be_read_later", || {
        let f = Fixture::new();
        for i in 0..=CODE_MAP_PACKAGES {
            f.write(&format!("p{i:04}/Cargo.toml"), "[package]\nname='empty'\n");
        }
        f.commit("empty packages");
        let repo = f.repo();
        let tip = head(&f);
        let mut links = repo.code_links(&tip, None, &token()).unwrap();
        assert_eq!(links.files, 0);
        assert_eq!(links.packages.len(), CODE_MAP_PACKAGES);
        assert!(links.limited);
        assert_eq!(links.unread.len(), 1);
        let folder = links.unread[0].folder.clone();
        let more = repo.code_links(&tip, Some(&[folder]), &token()).unwrap();
        assert_eq!(more.packages, links.unread);
        links.merge(more);
        assert!(!links.limited && links.unread.is_empty());
    });
}

#[test]
fn code_links_bound_codeowners_work_without_showing_partial_ownership() {
    isolated("ROCKET_CODE_MAP_TEST", "code_links_bound_codeowners_work_without_showing_partial_ownership", || {
        let f = Fixture::new();
        let rules: String = (0..10_000).map(|i| format!("/missing-{i}/** @owner\n")).collect();
        f.write("CODEOWNERS", &rules);
        for i in 0..200 { f.write(&format!("file-{i}.md"), "data\n"); }
        f.commit("bounded ownership");
        let links = f.repo().code_links(&head(&f), None, &token()).unwrap();
        assert!(links.owners_limited && links.limited);
        assert!(links.owners.is_none(), "partial rules must not mislabel files as unowned");
    });
}

#[test]
fn code_links_bound_path_followups_by_total_bytes() {
    isolated("ROCKET_CODE_MAP_TEST", "code_links_bound_path_followups_by_total_bytes", || {
        let f = Fixture::new();
        f.write("Cargo.toml", "[package]\nname='bounded'\n");
        let mut source = String::new();
        // These files are outside src/tests/examples/benches. They can only be
        // reached by the follow-up reader, not its initial package reservation.
        let body = format!("//{}\n", "x".repeat(1024 * 1024 - 3));
        for i in 0..66 {
            source.push_str(&format!("#[path = \"../shared/m{i}.rs\"]\nmod m{i};\n"));
            f.write(&format!("shared/m{i}.rs"), &body);
        }
        f.write("src/lib.rs", &source);
        f.commit("bounded follow-ups");
        let links = f.repo().code_links(&head(&f), None, &token()).unwrap();
        assert!(links.limited);
        assert!(links.files <= 64, "retained {} source files", links.files);
        assert_eq!(links.lines.len(), links.files);
        assert!(links.lines.len() > 1, "valid follow-ups still load");
        let cancelled = token(); cancelled.cancel();
        assert!(matches!(f.repo().code_links(&head(&f), None, &cancelled), Err(Error::Cancelled)));
    });
}

#[test]
fn code_links_cross_packages_tests_path_modules_and_codeowners() {
    isolated("ROCKET_CODE_MAP_TEST", "code_links_cross_packages_tests_path_modules_and_codeowners", || {
        let f = Fixture::new();
        f.write("Cargo.toml", "[workspace]\nmembers=['crates/ui','crates/core']\n");
        f.write("crates/core/Cargo.toml", "[package]\nname='engine'\n");
        f.write("crates/core/src/lib.rs", "pub mod store;\npub fn run() {}\n");
        f.write("crates/core/src/store.rs", "pub struct Store;\nuse crate::run;\n");
        f.write("crates/core/tests/smoke.rs", "mod common;\nuse engine::store::Store;\n#[test] fn t() { common::fixture(); }\n");
        f.write("crates/core/tests/common/mod.rs", "pub fn fixture() {}\n");
        f.write("crates/ui/Cargo.toml", "[package]\nname='ui-shell'\n[dependencies]\nengine={path='../core'}\n");
        f.write(
            "crates/ui/src/lib.rs",
            "mod view;\nuse engine::run;\n#[cfg(test)]\n#[path = \"../../core/tests/common/mod.rs\"]\nmod shared;\npub fn start() { run(); view::draw(); }\n#[cfg(test)]\nfn check() { shared::fixture(); }\n",
        );
        f.write("crates/ui/src/view.rs", "pub fn draw() {}\n");
        f.write("tools/package.json", "{\"name\": \"tools\"}\n");
        f.write("tools/a.js", "const b = require('./b.js');\n");
        f.write("tools/b.js", "module.exports = 1;\n");
        f.write("web/package.json", "{\"name\": \"web\"}\n");
        f.write("web/index.js", "import t from 'tools';\nimport fs from 'node:fs';\n");
        f.write(".github/CODEOWNERS", "# owners\n/crates/core/ @core-team\n*.md @docs\n/web/\n");
        f.write("README.md", "hello\n");
        f.commit("code");
        let tip = head(&f);
        let repo = f.repo();
        let links = repo.code_links(&tip, None, &token()).unwrap();
        let found = pairs(&links);
        for expected in [
            "crates/core/src/store.rs -> crates/core/src/lib.rs",
            "crates/core/tests/smoke.rs -> crates/core/src/lib.rs",
            "crates/core/tests/smoke.rs -> crates/core/tests/common/mod.rs",
            "crates/ui/src/lib.rs -> crates/core/",
            "crates/ui/src/lib.rs -> crates/ui/src/view.rs",
            "crates/ui/src/lib.rs -> crates/core/tests/common/mod.rs",
            "tools/a.js -> tools/b.js",
            "web/index.js -> tools/",
        ] {
            assert!(found.contains(&expected.to_string()), "missing {expected}: {found:#?}");
        }
        assert!(!found.iter().any(|p| p.contains("node:fs")), "outside packages are not drawn: {found:#?}");
        assert_eq!(links.packages.len(), 4, "{:?}", links.packages);
        assert!(links.unread.is_empty() && !links.limited);
        // Nine code files: the #[path] file ui shares with core's tests counts once.
        assert_eq!(links.files, 9);
        assert_eq!(links.lines.get(b"crates/ui/src/lib.rs".as_slice()), Some(&8));
        let owners = links.owners.as_ref().unwrap();
        assert_eq!(owners.file, b".github/CODEOWNERS");
        assert!(!owners.gitlab);
        assert_eq!(owners.rules, 3);
        let set = |p: &str| owners.files.get(p.as_bytes()).copied();
        let core = set("crates/core/src/lib.rs").flatten().unwrap();
        assert_eq!(owners.sets[core as usize], vec!["@core-team".to_string()]);
        assert_eq!(owners.sets[set("README.md").flatten().unwrap() as usize], vec!["@docs".to_string()]);
        assert_eq!(set("web/index.js"), Some(None), "a line without owners leaves files unowned");
        assert_eq!(set("tools/a.js"), None, "no line matches");
        // One folder alone, as opening a folder past the limit reads it.
        let core_only = repo.code_links(&tip, Some(&[b"crates/core".to_vec()]), &token()).unwrap();
        assert_eq!(core_only.packages.len(), 1);
        assert!(core_only.owners.is_none());
        assert!(pairs(&core_only).iter().all(|p| p.starts_with("crates/core/")));
        // Kinds come from paths alone.
        assert_eq!(file_kind(b"crates/core/tests/smoke.rs"), FileKind::Tests);
        assert_eq!(file_kind(b"crates/core/Cargo.toml"), FileKind::Config);
    });
}

#[test]
fn cargo_package_references_follow_both_endpoints_and_the_selected_workspace() {
    isolated("ROCKET_CODE_MAP_TEST", "cargo_package_references_follow_both_endpoints_and_the_selected_workspace", || {
        let f = Fixture::new();
        let member = "nested/client/Cargo.toml";
        let workspace = "nested/Cargo.toml";
        let tool = "工具#1/Cargo.toml";
        f.write("Cargo.toml", "[package]\nname='host'\n[workspace]\n[workspace.dependencies]\nworkspace={package='engine',path='decoy'}\n");
        let provider = [
            "\u{feff}[workspace]", "members = [", "    'client', 'peer',", "]",
            "[workspace.dependencies.'workspace']", "package='engine'", "  path = '../one' # selected path",
        ].join("\r\n");
        let caller = [
            "\u{feff}[package]", "name='client'", "[dependencies]", "\"workspace\" . workspace = true",
            "host = {path='../..'}", "registry = '1'", "# fake={path='../../decoy'}",
            "[dev-dependencies]", "helper = {package='tools', path = '../../工具#1'} # another '../../工具#1'",
            "[target.'cfg(target_os = \"windows\")'.build-dependencies.'again']", "package='tools'", "    path = '../../工具#1'",
            "[target.'cfg(unix)'.dependencies.workspace]", "  \"workspace\" = true",
        ].join("\r\n");
        f.write(member, &caller);
        f.write(workspace, &provider);
        f.write("nested/peer/Cargo.toml", "[package]\nname='peer'\n[dependencies]\nworkspace={workspace=true}\n");
        for dir in ["one", "two", "decoy"] { f.write(&format!("{dir}/Cargo.toml"), "[package]\nname='engine'\n"); }
        f.write(tool, "[package]\nname='tools'\n");
        f.write("registry/Cargo.toml", "[package]\nname='registry'\n");
        f.commit("Inherit the first local engine");
        let older = head(&f);
        let moved = format!("# member moved\n\n{}", caller.trim_start_matches('\u{feff}'));
        let retargeted = format!("# workspace moved\n{}", provider.trim_start_matches('\u{feff}').replace("../one", "../two"));
        f.write(member, &moved);
        f.write(workspace, &retargeted);
        f.commit("Move the declarations and retarget the workspace dependency");
        let newer = head(&f);
        for file in [member, workspace] { f.write(file, "# staged replacement"); }
        f.run(&["add", "--", member, workspace]);
        for file in [member, workspace] { std::fs::remove_file(f.repository.join(file)).unwrap(); }
        let repo = f.repo();
        for (tip, text, shared, shift, ws_shift, engine, unused) in [
            (older, &caller, &provider, 0, 0, "one", "two"), (newer, &moved, &retargeted, 2, 1, "two", "one"),
        ] {
            let map = repo.repository_map(&MapOptions { kind: MapKind::Code, revision: tip.to_string(), ..Default::default() }, &token()).unwrap();
            let node = |path: &str| map.nodes.iter().position(|n| n.kind == MapNodeKind::Crate && n.path.as_deref() == Some(path.as_bytes())).unwrap();
            let sites = |package: &str| map.package_reference_sites(node(package)).into_iter().flatten().collect::<Vec<_>>();
            let client = sites("nested/client");
            assert_eq!(client.len(), 6, "{client:#?}");
            let engine_file = format!("{engine}/Cargo.toml");
            let engine_path = format!("../{engine}");
            for (source, row, kind, target, package, mark, occurrence) in [
                (member, 4 + shift, "inherited dependency", engine_file.as_str(), engine, "workspace", 1),
                (member, 14 + shift, "inherited dependency", engine_file.as_str(), engine, "workspace", 0),
                (workspace, 7 + ws_shift, "workspace dependency", engine_file.as_str(), engine, engine_path.as_str(), 0),
                (member, 5 + shift, "path dependency", "Cargo.toml", "Cargo.toml", "../..", 0),
                (member, 9 + shift, "path dependency", tool, "工具#1", "../../工具#1", 0),
                (member, 12 + shift, "path dependency", tool, "工具#1", "../../工具#1", 0),
            ] {
                let site = client.iter().copied().find(|s| s.source.as_ref() == source.as_bytes() && s.line == row as u32).unwrap();
                let bytes = if source == member { text } else { shared };
                let col = bytes.lines().nth(row - 1).unwrap().match_indices(mark).nth(occurrence).unwrap().0;
                assert_eq!((site.kind, site.target.as_ref(), site.columns), (kind, target.as_bytes(), (col as u32, (col + mark.len()) as u32)));
                assert!(sites(package).contains(&site));
            }
            assert_eq!(map.links.iter().filter(|e| e.from == node("nested/client") && e.kind == MapLinkKind::DependsOn).count(), 3);
            assert_eq!(sites(engine).len(), 4, "two client entries, one peer entry and one shared definition");
            assert_eq!(sites("Cargo.toml").len(), 1, "only the incoming dependency belongs to the root package");
            let peer = sites("nested/peer");
            assert_eq!(peer.len(), 2);
            assert!(peer.iter().all(|s| s.source.as_ref() == workspace.as_bytes() || s.source.as_ref() == b"nested/peer/Cargo.toml"));
            for package in [unused, "registry", "decoy"] { assert!(sites(package).is_empty()); }
            for (path, bytes) in [(member, text), (workspace, shared)] {
                let site = client.iter().find(|s| s.source.as_ref() == path.as_bytes()).unwrap();
                let SearchFileContent::Whole(file) = repo.map_reference_file(&tip, site, &token()).unwrap() else { panic!("small committed manifest") };
                assert_eq!(&file.bytes, bytes.as_bytes());
            }
        }
    });
}

#[test]
fn rust_local_crate_imports_keep_their_written_sites_across_revisions() {
    isolated("ROCKET_CODE_MAP_TEST", "rust_local_crate_imports_keep_their_written_sites_across_revisions", || {
        let f = Fixture::new();
        let caller = "app/src/view.rs";
        let manifest = "[package]\nname='root-lib'\n[workspace]\nmembers=['app','left','tools']\nexclude=['right']\n[workspace.dependencies]\napi-kit={package='engine',path='left'}\n";
        f.write("Cargo.toml", manifest);
        f.write("src/lib.rs", "pub struct Root;");
        for dir in ["left", "right"] {
            f.write(&format!("{dir}/Cargo.toml"), "[package]\nname='engine'\nversion='0.1.0'\n");
            f.write(&format!("{dir}/src/lib.rs"), "pub struct Widget; pub struct r#type; pub mod nested { pub struct Leaf; }");
        }
        f.write("tools/Cargo.toml", "[package]\nname='tools'\n[lib]\nname='generator'\n");
        f.write("tools/src/lib.rs", "pub struct Tool;");
        f.write("third/Cargo.toml", "[package]\nname='third'\nversion='1.0.0'\n");
        f.write("third/src/lib.rs", "pub struct Missing;");
        f.write("app/Cargo.toml", "[package]\nname='client'\n[lib]\nname='client_api'\n[dependencies]\napi-kit.workspace=true\nroot-lib={path='..'}\nthird='1'\n[build-dependencies]\ntools={path='../tools'}\n");
        f.write("app/src/lib.rs", "mod view; mod bare; pub mod own { pub struct Widget; }");
        let bare = [
            "use api_kit;", "use api_kit::Widget;", "use api_kit as kit;", "use kit::nested::Leaf;",
            "mod bridge { pub use ::api_kit as external; }",
            "fn via_glob() { use self::bridge::*; use external::Widget; }",
            "fn shadow() { use third as api_kit; use api_kit::Missing; }",
            "mod same { use api_kit::Widget as api_kit; }",
            "fn cycle() { use circular as api_kit; use api_kit as circular; use circular::Widget; }",
        ].join("\n");
        f.write("app/src/bare.rs", &bare);
        f.write("app/build.rs", "use generator::Tool; use api_kit::Widget; fn main() {}");
        f.write("app/tests/smoke.rs", "use client_api as library;");
        let original = [
            "\u{feff}// import sites", "pub use api_kit::{", "    r#type as Kind,", "    Widget,", "};",
            "/* 雪 */ use ::api_kit::Widget as First; use ::api_kit::Widget as Second;",
            "pub(crate) use api_kit::nested::*;", "use root_lib::Root;", "use third::Missing;",
            "const TEXT: &str = stringify!(use api_kit::Widget;);",
            "mod nested { mod api_kit { pub struct Widget; } use api_kit::Widget; }",
            "fn scoped() { use crate::own as api_kit; use api_kit::Widget; }",
        ].join("\r\n");
        f.write(caller, &original);
        f.commit("Import the left engine");
        let older = head(&f);
        let moved = format!("// moved\n\n{}", original.trim_start_matches('\u{feff}'));
        f.write(caller, &moved);
        f.write("Cargo.toml", manifest.replace("path='left'", "path='right'"));
        f.commit("Move imports and switch the path dependency");
        let newer = head(&f);
        f.write(caller, "// staged replacement");
        f.run(&["add", "--", caller]);
        std::fs::remove_file(f.repository.join(caller)).unwrap();
        let repo = f.repo();
        for (tip, text, shift, target, unused) in [(older, &original, 0usize, "left", "right"), (newer, &moved, 2, "right", "left")] {
            let folders = repo.code_links(&tip, Some(&[b"app".to_vec()]), &token()).unwrap();
            assert!(pairs(&folders).contains(&format!("{caller} -> {target}/")));
            let map = repo.repository_map(&MapOptions { kind: MapKind::Modules, revision: tip.to_string(),
                package: Some(PackageRef { folder: b"app".to_vec(), language: ModuleLanguage::Rust }), ..Default::default()
            }, &token()).unwrap();
            for index in [&folders.references, &map.modules.as_ref().unwrap().references] {
                let incoming = index.for_file(target.as_bytes()).expect("written imports of the committed dependency");
                let sites: Vec<_> = incoming.iter().filter(|s| s.source.as_ref() == caller.as_bytes()).collect();
                assert_eq!(sites.len(), 5);
                for (site, (row, name, occurrence, kind)) in sites.iter().zip([
                    (3, "r#type", 0, "pub use"), (4, "Widget", 0, "pub use"),
                    (6, "Widget", 0, "use"), (6, "Widget", 1, "use"), (7, "*", 0, "pub(crate) use"),
                ]) {
                    let col = text.lines().nth(row + shift - 1).unwrap().match_indices(name).nth(occurrence).unwrap().0;
                    assert_eq!((site.line as usize, site.columns, site.kind), (row + shift, (col as u32, (col + name.len()) as u32), kind));
                    assert!(index.for_file(caller.as_bytes()).unwrap().contains(site));
                }
                assert!(index.for_file(unused.as_bytes()).is_none());
                assert!(index.for_file(b"third").is_none(), "registry dependencies can share a local package name");
                let through_aliases: Vec<_> = incoming.iter().filter(|s| s.source.as_ref() == b"app/src/bare.rs").map(|s| {
                    let row = bare.lines().nth(s.line as usize - 1).unwrap();
                    (s.line, &row[s.columns.0 as usize..s.columns.1 as usize])
                }).collect();
                assert_eq!(through_aliases, [(1, "api_kit"), (2, "Widget"), (3, "api_kit"), (4, "Leaf"),
                    (5, "api_kit"), (6, "Widget"), (8, "Widget")]);
                assert!(index.for_file(b"src/lib.rs").unwrap().iter().any(|s| s.source.as_ref() == caller.as_bytes() && s.line as usize == 8 + shift));
                let SearchFileContent::Whole(file) = repo.map_reference_file(&tip, sites[0], &token()).unwrap() else { panic!("small committed source") };
                assert_eq!(&file.bytes, text.as_bytes());
            }
            let build = folders.references.for_file(b"app/build.rs").unwrap();
            assert_eq!(build.len(), 1);
            assert_eq!(build.first().unwrap().target.as_ref(), b"tools");
            let test = folders.references.for_file(b"app/tests/smoke.rs").unwrap().first().unwrap();
            assert_eq!((test.target.as_ref(), test.columns), (b"app/src/lib.rs".as_slice(), (4, 14)));
        }
    });
}

#[test]
fn rust_imports_follow_the_callers_committed_dependency_paths() {
    isolated("ROCKET_CODE_MAP_TEST", "rust_imports_follow_the_callers_committed_dependency_paths", || {
        let f = Fixture::new();
        f.write("Cargo.toml", "[workspace]\nmembers=['app','a-lib']\nexclude=['z-lib','registry-only']\n");
        for (folder, name, version) in [("a-lib", "shared", "0.1.0"), ("z-lib", "shared", "0.2.0"), ("registry-only", "registry-only", "1.0.0")] {
            f.write(&format!("{folder}/Cargo.toml"), format!("[package]\nname='{name}'\nversion='{version}'\nedition='2024'\n"));
            f.write(&format!("{folder}/src/lib.rs"), "pub struct Marker;\n");
        }
        let manifest = "[package]\nname='app'\nversion='0.1.0'\nedition='2024'\n[dependencies]\nshared={path='../a-lib'}\nregistry-only='1'\n[dependencies.other-shared]\npackage='shared'\npath='../z-lib'\n";
        f.write("app/Cargo.toml", manifest);
        f.write("app/src/lib.rs", "mod renamed;\nuse shared::Marker;\nuse registry_only::Marker as External;\n");
        f.write("app/src/renamed.rs", "use other_shared::Marker;\n");
        f.write("app/tests/smoke.rs", "use app as library;\n");
        f.commit("choose the first shared crate");
        let first = head(&f);
        let repo = f.repo();
        let swapped = manifest.replace("shared={path='../a-lib'}", "shared={path='../z-lib'}")
            .replace("package='shared'\npath='../z-lib'", "package='shared'\npath='../a-lib'");
        f.write("app/Cargo.toml", swapped);
        for only in [None, Some(vec![b"app".to_vec()])] {
            let found = pairs(&repo.code_links(&first, only.as_deref(), &token()).unwrap());
            assert!(found.contains(&"app/src/lib.rs -> a-lib/".into()), "{found:#?}");
            assert!(!found.contains(&"app/src/lib.rs -> z-lib/".into()), "{found:#?}");
            assert!(found.contains(&"app/src/renamed.rs -> z-lib/".into()), "{found:#?}");
            assert!(!found.iter().any(|edge| edge.ends_with(" -> registry-only/")), "{found:#?}");
            assert!(found.contains(&"app/tests/smoke.rs -> app/src/lib.rs".into()), "{found:#?}");
        }
        f.commit("switch the direct dependency");
        let found = pairs(&repo.code_links(&head(&f), None, &token()).unwrap());
        assert!(found.contains(&"app/src/lib.rs -> z-lib/".into()), "{found:#?}");
        assert!(!found.contains(&"app/src/lib.rs -> a-lib/".into()), "{found:#?}");
        assert!(found.contains(&"app/src/renamed.rs -> a-lib/".into()), "{found:#?}");
    });
}

#[test]
fn inherited_rust_dependencies_agree_in_folders_and_packages() {
    isolated("ROCKET_CODE_MAP_TEST", "inherited_rust_dependencies_agree_in_folders_and_packages", || {
        let f = Fixture::new();
        f.write("Cargo.toml", "[workspace]\nmembers=['apps/client','lib/selected','tools/gen']\nexclude=[\n  'archive', # stand-alone crates\n  'apps',\n]\n[workspace.dependencies]\napi-alias={package='shared',path='lib/selected'}\nbuild-helper={path='tools/gen'}\n");
        f.write("apps/client/Cargo.toml", "[package]\nname='client'\nversion='0.1.0'\nedition='2024'\nbuild='build/tool.rs'\n[lib]\nname='client_api'\n[dependencies]\napi-alias.workspace=true\n[build-dependencies.build-helper]\nworkspace=true\n");
        f.write("apps/client/src/lib.rs", "pub use api_alias::Marker;\n#[cfg(any())] use generator::Token;\n");
        f.write("apps/client/tests/smoke.rs", "use client_api::Marker;\n");
        f.write("apps/client/build/tool.rs", "use generator::Token;\n#[cfg(any())] use api_alias::Marker;\nfn main() {}\n");
        for folder in ["lib/selected", "archive"] {
            f.write(&format!("{folder}/Cargo.toml"), "[package]\nname='shared'\nversion='0.1.0'\n");
            f.write(&format!("{folder}/src/lib.rs"), "pub struct Marker;\n");
        }
        f.write("archive/old/Cargo.toml", "[package]\nname='old'\nversion='0.1.0'\n[dependencies]\napi-alias.workspace=true\n");
        f.write("archive/old/src/lib.rs", "use api_alias::Marker;\n");
        f.write("tools/gen/Cargo.toml", "[package]\nname='build-helper'\nversion='0.1.0'\n[lib]\nname='generator'\n");
        f.write("tools/gen/src/lib.rs", "pub struct Token;\n");
        f.commit("workspace dependencies");
        let repo = f.repo();
        let tip = head(&f);
        f.write("Cargo.toml", "[workspace]\n");
        let found = pairs(&repo.code_links(&tip, Some(&[b"apps/client".to_vec(), b"archive/old".to_vec()]), &token()).unwrap());
        assert_eq!(found, [
            "apps/client/build/tool.rs -> tools/gen/",
            "apps/client/src/lib.rs -> lib/selected/",
            "apps/client/tests/smoke.rs -> apps/client/src/lib.rs",
        ]);
        let map = repo.repository_map(&MapOptions { revision: tip.to_string(), ..Default::default() }, &token()).unwrap();
        assert!(!map.links.iter().any(|e| e.kind == MapLinkKind::DependsOn && map.nodes[e.from].key == b"archive/old"));
        let mut destinations: Vec<_> = map.links.iter()
            .filter(|e| e.kind == MapLinkKind::DependsOn && map.nodes[e.from].key == b"apps/client")
            .map(|e| map.nodes[e.to].key.as_slice()).collect();
        destinations.sort();
        assert_eq!(destinations, [b"lib/selected".as_slice(), b"tools/gen"]);
    });
}

#[test]
fn code_links_reach_packages_at_the_top_and_files_of_other_projects() {
    isolated("ROCKET_CODE_MAP_TEST", "code_links_reach_packages_at_the_top_and_files_of_other_projects", || {
        let f = Fixture::new();
        // A Go module at the top: its top package has no folder card, so its files stand
        // for it, both ways.
        f.write("go.mod", "module example.com/app\n\ngo 1.22\n");
        f.write("app.go", "package app\n\nimport \"example.com/app/internal/store\"\n\nfunc Run() { store.Open() }\n");
        f.write("version.go", "package app\nconst Version = 1\n");
        f.write("generate.go", "//go:build ignore\n\npackage main\n");
        f.write("internal/store/store.go", "package store\n\nfunc Open() {}\n");
        f.write("cmd/tool/main.go", "package main\n\nimport \"example.com/app\"\n\nfunc main() { app.Run() }\n");
        // A Cargo package at the top, used by a member: its library stands for it.
        f.write("Cargo.toml", "[package]\nname='root-lib'\n[workspace]\nmembers=['member']\n");
        f.write("src/lib.rs", "pub fn hello() {}\n");
        f.write("member/Cargo.toml", "[package]\nname='member'\n[dependencies]\nroot-lib={path='..'}\n");
        f.write("member/src/lib.rs", "use root_lib::hello;\npub fn go() { hello(); }\n");
        // A relative import into another project names that file.
        f.write("scripts/package.json", "{\"name\": \"scripts\", \"type\": \"module\"}\n");
        f.write("scripts/build.js", "import util from '../lib/util.js';\n");
        f.write("lib/util.js", "export default 1;\n");
        f.commit("top");
        let tip = head(&f);
        let links = f.repo().code_links(&tip, None, &token()).unwrap();
        let found = pairs(&links);
        for expected in ["app.go -> internal/store/", "cmd/tool/ -> app.go", "member/src/lib.rs -> src/lib.rs", "scripts/build.js -> lib/util.js"] {
            assert!(found.contains(&expected.to_string()), "missing {expected}: {found:#?}");
        }
        assert!(links.ends.iter().all(|e| !e.path.is_empty()), "no end is the top folder: {found:#?}");
        let sites = |file: &[u8]| links.references.for_node(file).unwrap().map(|s| (s.source.to_vec(), s.target.to_vec(), s.line)).collect::<Vec<_>>();
        let incoming = (b"cmd/tool/main.go".to_vec(), b".".to_vec(), 3);
        assert_eq!(sites(b"version.go"), [incoming.clone()]);
        assert_eq!(sites(b"app.go"), [(b"app.go".to_vec(), b"internal/store".to_vec(), 3), incoming.clone()]);
        assert_eq!(sites(b"cmd/tool"), [incoming]);
        assert!(links.references.for_node(b"generate.go").is_none());
        let modules = f.repo().repository_map(&MapOptions { kind: MapKind::Modules,
            package: Some(PackageRef { folder: Vec::new(), language: ModuleLanguage::Go }), ..Default::default()
        }, &token()).unwrap().modules.unwrap();
        assert_eq!(modules.references.for_node(b"").unwrap().count(), 2);
        // A later read of a sibling module can add incoming sites before or after the
        // root module is read. Only its verified package files stand for the root.
        f.write("peer/go.mod", "module example.com/peer\n");
        f.write("peer/peer.go", "package peer\nimport _ \"example.com/app\"\n");
        f.commit("Peer imports the root package");
        let tip = head(&f);
        let repo = f.repo();
        let root = repo.code_links(&tip, Some(&[Vec::new()]), &token()).unwrap();
        let peer = repo.code_links(&tip, Some(&[b"peer".to_vec()]), &token()).unwrap();
        for (mut first, second) in [(root.clone(), peer.clone()), (peer, root)] {
            first.merge(second);
            assert!(first.references.for_node(b"generate.go").is_none());
            assert_eq!(first.references.for_node(b"version.go").unwrap().count(), 2);
        }
    });
}

#[test]
fn code_history_counts_commits_by_path_with_the_pinned_mailmap() {
    isolated("ROCKET_CODE_MAP_TEST", "code_history_counts_commits_by_path_with_the_pinned_mailmap", || {
        let f = Fixture::new();
        f.run(&["config", "user.name", "Alias"]);
        f.run(&["config", "user.email", "old@example.invalid"]);
        f.write("src/a.rs", "1\n");
        f.commit("one");
        f.run(&["commit", "--allow-empty", "-m", "metadata only"]);
        f.run(&["config", "user.name", "林安"]);
        f.run(&["config", "user.email", "canonical@example.invalid"]);
        f.write(".mailmap", "林安 <canonical@example.invalid> Alias <old@example.invalid>\n");
        f.write("src/a.rs", "2\n");
        f.write("src/deep/b.rs", "b\n");
        f.commit("two");
        f.run(&["config", "user.name", "Other"]);
        f.run(&["config", "user.email", "other@example.invalid"]);
        f.write("docs/guide.md", "g\n");
        f.write("src/deep/b.rs", "b2\n");
        f.commit("three");
        // A merge commit is left out.
        f.run(&["checkout", "-b", "side", "HEAD~1"]);
        f.write("side.txt", "s\n");
        f.commit("side");
        f.run(&["checkout", "main"]);
        f.run(&["merge", "--no-ff", "-m", "merge side", "side"]);
        let tip = head(&f);
        let history = f.repo().code_history(&tip, &token()).unwrap();
        assert_eq!(history.commits.len(), 5, "include the empty commit, exclude the merge");
        assert!(!history.limited);
        assert_eq!(history.authors.len(), 2, "Alias is 林安 through the snapshot's .mailmap: {:?}", history.authors);
        assert_eq!(history.file_commits(b"src/a.rs", None), 2);
        assert_eq!(history.folder_commits(b"src", false, None), 3);
        assert_eq!(history.folder_commits(b"src", true, None), 2);
        let (owner, commits) = history.owner(b"src/a.rs").unwrap();
        assert_eq!(history.authors[owner as usize], "林安".as_bytes());
        assert_eq!(commits, 2);
        // Commits on the same day; a period after them all counts none.
        let newest = history.commits[0].time;
        assert_eq!(history.folder_commits(b"", false, Some(newest + 1)), 0);
    });
}

#[test]
fn code_history_preserves_control_prefixed_paths_in_git_objects() {
    isolated("ROCKET_CODE_MAP_TEST", "code_history_preserves_control_prefixed_paths_in_git_objects", || {
        let f = Fixture::new();
        f.write("data", "ordinary file content");
        let oid = String::from_utf8(f.run(&["hash-object", "-w", "data"])).unwrap();
        let oid = oid.trim();
        // Git trees can store these names even on systems that cannot check them out.
        // The second name follows the first path's NUL separator directly.
        let records = f.root.join("tree-input");
        let entries = ["\x01first", "\x01second"].map(|name| format!("100644 blob {oid}\t{name}\0"));
        std::fs::write(&records, entries.concat()).unwrap();
        let tree = f.command(&f.repository, &["mktree", "-z"])
            .stdin(std::fs::File::open(records).unwrap())
            .output()
            .unwrap();
        assert!(tree.status.success(), "{}", String::from_utf8_lossy(&tree.stderr));
        let tree_id = String::from_utf8(tree.stdout).unwrap();
        let commit = String::from_utf8(f.run(&["commit-tree", tree_id.trim(), "-m", "two paths"])).unwrap();
        let tip = ObjectId::parse(commit.trim()).unwrap();
        let history = f.repo().code_history(&tip, &token()).unwrap();
        assert_eq!(history.commits.len(), 1);
        assert_eq!(history.commits[0].id, tip);
        assert_eq!(history.paths.len(), 2);
        assert_eq!(history.file_commits(b"\x01first", None), 1);
        assert_eq!(history.file_commits(b"\x01second", None), 1);
    });
}

#[test]
fn code_changes_compare_from_where_branches_split() {
    isolated("ROCKET_CODE_MAP_TEST", "code_changes_compare_from_where_branches_split", || {
        let f = Fixture::new();
        f.write("src/a.rs", "one\ntwo\n");
        f.write("src/old.rs", "keep\n");
        f.write("gone.txt", "bye\n");
        f.commit("base");
        f.run(&["branch", "base"]);
        f.run(&["checkout", "-b", "feature"]);
        f.write("src/a.rs", "one\nTWO\nthree\n");
        f.run(&["mv", "src/old.rs", "src/new.rs"]);
        f.run(&["rm", "gone.txt"]);
        f.write("added.md", "new\n");
        f.commit("feature work");
        // The base moves on after the split; its change is not the feature's.
        f.run(&["checkout", "base"]);
        f.write("base-only.txt", "later\n");
        f.commit("base later");
        f.run(&["checkout", "feature"]);
        let tip = head(&f);
        let repo = f.repo();
        let changes = repo.code_changes("base", &tip, &token()).unwrap();
        assert_eq!(changes.outcome, ChangesOutcome::Ready);
        assert_eq!(changes.commits, 1);
        let by = |p: &str| changes.files.iter().find(|c| c.path.as_bytes() == p.as_bytes()).map(|c| c.change);
        assert_eq!(by("src/a.rs"), Some(Change::Modified));
        assert_eq!(by("src/new.rs"), Some(Change::Renamed));
        assert_eq!(by("gone.txt"), Some(Change::Deleted));
        assert_eq!(by("added.md"), Some(Change::Added));
        assert_eq!(by("base-only.txt"), None);
        assert_eq!(changes.lines.get(b"src/a.rs".as_slice()), Some(&(2, 1)));
        // Nothing changed since itself; unknown names and unrelated history are states.
        let same = repo.code_changes("feature", &tip, &token()).unwrap();
        assert_eq!((same.outcome, same.files.len()), (ChangesOutcome::Ready, 0));
        assert_eq!(repo.code_changes("no-such-branch", &tip, &token()).unwrap().outcome, ChangesOutcome::BaseNotFound);
        f.run(&["checkout", "--orphan", "unrelated"]);
        f.run(&["rm", "-r", "--cached", "--quiet", "."]);
        f.write("other.txt", "x\n");
        f.run(&["add", "other.txt"]);
        f.run(&["commit", "--no-verify", "-m", "unrelated"]);
        f.run(&["checkout", "-f", "feature"]);
        assert_eq!(repo.code_changes("unrelated", &tip, &token()).unwrap().outcome, ChangesOutcome::NoCommonHistory);
    });
}
