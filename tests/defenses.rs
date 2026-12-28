mod support;

use serde_json::Value;
use stardome::texts::Lang;
use support::Project;

const NONE: [&str; 0] = [];

fn log(project: &Project) -> Value {
    let mut modules = stardome::modules(Lang::Es);
    modules.retain(|module| module.name() == "stardome:defenses");
    project.sarif(&["--changes"], &modules)
}

fn change(before: &[(&str, &str)], after: &[(&str, &str)]) -> Vec<String> {
    let project = Project::with(before);
    for (path, _) in before {
        project.remove(path);
    }
    for (path, text) in after {
        project.write(path, text);
    }
    let log = log(&project);
    let results = log["runs"][0]["results"].as_array().unwrap().iter();
    results
        .map(|result| {
            let level = match result["level"].as_str().unwrap() {
                "error" => "high",
                "warning" => "medium",
                _ => "low",
            };
            let rule = result["ruleId"].as_str().unwrap();
            format!("{} {level}", rule.trim_start_matches("stardome:defenses/"))
        })
        .collect()
}

fn edit(path: &str, before: &str, after: &str) -> Vec<String> {
    change(&[(path, before)], &[(path, after)])
}

struct Case {
    path: &'static str,
    strong: &'static str,
    weak: &'static str,
    told: &'static str,
}

const fn case(
    path: &'static str,
    strong: &'static str,
    weak: &'static str,
    told: &'static str,
) -> Case {
    Case { path, strong, weak, told }
}

const CERTIFICATE: &str = "unverified-certificate high";
const ORIGIN: &str = "open-cors medium";
const ACCESS: &str = "removed-access-check high";
const PROTECTION: &str = "disabled-protection medium";
const MODE: &str = "widened-file-mode medium";

const CASES: &[Case] = &[
    case(
        "src/a.ts",
        "const agent = new Agent({ rejectUnauthorized: true })\n",
        "const agent = new Agent({ rejectUnauthorized: false })\n",
        CERTIFICATE,
    ),
    case(
        "src/a.js",
        "run()\n",
        "process.env.NODE_TLS_REJECT_UNAUTHORIZED = '0'\nrun()\n",
        CERTIFICATE,
    ),
    case(
        "src/a.py",
        "import requests\nrequests.get(url, verify=True)\n",
        "import requests\nrequests.get(url, verify=False)\n",
        CERTIFICATE,
    ),
    case(
        "src/b.py",
        "context = ssl.create_default_context()\n",
        "context = ssl._create_unverified_context()\n",
        CERTIFICATE,
    ),
    case(
        "a.go",
        "c := &tls.Config{InsecureSkipVerify: false}\n",
        "c := &tls.Config{InsecureSkipVerify: true}\n",
        CERTIFICATE,
    ),
    case(
        "src/a.rs",
        "fn a() { Client::builder().build(); }\n",
        "fn a() { Client::builder().danger_accept_invalid_certs(true).build(); }\n",
        CERTIFICATE,
    ),
    case(
        "src/A.java",
        "class A { void a() { b.build(); } }\n",
        "class A { void a() { b.setSSLHostnameVerifier(NoopHostnameVerifier.INSTANCE).build(); } }\n",
        CERTIFICATE,
    ),
    case(
        "src/A.kt",
        "val c = builder.build()\n",
        "val c = builder.hostnameVerifier { _, _ -> true }.build()\n",
        CERTIFICATE,
    ),
    case(
        "src/a.php",
        "<?php\ncurl_setopt($c, CURLOPT_SSL_VERIFYPEER, true);\n",
        "<?php\ncurl_setopt($c, CURLOPT_SSL_VERIFYPEER, false);\n",
        CERTIFICATE,
    ),
    case(
        "lib/a.rb",
        "http.verify_mode = OpenSSL::SSL::VERIFY_PEER\n",
        "http.verify_mode = OpenSSL::SSL::VERIFY_NONE\n",
        CERTIFICATE,
    ),
    case(
        "src/A.cs",
        "h.ServerCertificateCustomValidationCallback = Check;\n",
        "h.ServerCertificateCustomValidationCallback = (a, b, c, d) => true;\n",
        CERTIFICATE,
    ),
    case(
        "src/c.ts",
        "app.enableCors({ origin: ['https://a.example'] })\n",
        "app.enableCors({ origin: '*' })\n",
        ORIGIN,
    ),
    case(
        "src/c.py",
        "app.add_middleware(CORSMiddleware, allow_origins=['https://a.example'])\n",
        "app.add_middleware(CORSMiddleware, allow_origins=['*'])\n",
        ORIGIN,
    ),
    case(
        "c.go",
        "c := cors.Config{AllowOrigins: []string{\"https://a.example\"}}\n",
        "c := cors.Config{AllowOrigins: []string{\"*\"}}\n",
        ORIGIN,
    ),
    case(
        "src/c.rs",
        "fn a() { CorsLayer::new().allow_origin(origin) }\n",
        "fn a() { CorsLayer::new().allow_origin(Any) }\n",
        ORIGIN,
    ),
    case(
        "src/C.java",
        "class C { void a() { r.allowedOrigins(\"https://a.example\"); } }\n",
        "class C { void a() { r.allowedOrigins(\"*\"); } }\n",
        ORIGIN,
    ),
    case(
        "config/cors.php",
        "<?php\nreturn ['allowed_origins' => ['https://a.example']];\n",
        "<?php\nreturn ['allowed_origins' => ['*']];\n",
        ORIGIN,
    ),
    case(
        "config/cors.rb",
        "use Rack::Cors do\n  origins 'a.example'\nend\n",
        "use Rack::Cors do\n  origins '*'\nend\n",
        ORIGIN,
    ),
    case("src/C.cs", "p.WithOrigins(\"https://a.example\");\n", "p.AllowAnyOrigin();\n", ORIGIN),
    case(
        "src/v.py",
        "@login_required\ndef account(request):\n    return page(request)\n",
        "def account(request):\n    return page(request)\n",
        ACCESS,
    ),
    case(
        "src/w.py",
        "@app.get('/a')\ndef a(user=Depends(get_current_user)):\n    return 1\n",
        "@app.get('/a')\ndef a():\n    return 1\n",
        ACCESS,
    ),
    case(
        "src/x.py",
        "class A(APIView):\n    permission_classes = [IsAuthenticated]\n",
        "class A(APIView):\n    permission_classes = [AllowAny]\n",
        ACCESS,
    ),
    case(
        "src/y.py",
        "class A(LoginRequiredMixin, View):\n    pass\n",
        "class A(View):\n    pass\n",
        ACCESS,
    ),
    case(
        "src/r.js",
        "router.get('/a', requireAuth, show)\nrouter.get('/b', list)\n",
        "router.get('/a', show)\nrouter.get('/b', list)\n",
        ACCESS,
    ),
    case(
        "src/s.js",
        "app.use(requireAuth)\napp.get('/a', show)\n",
        "app.get('/a', show)\n",
        ACCESS,
    ),
    case(
        "src/n.ts",
        "@Controller('a')\nexport class A {\n  @UseGuards(AuthGuard)\n  @Get()\n  all() { return 1 }\n}\n",
        "@Controller('a')\nexport class A {\n  @Get()\n  all() { return 1 }\n}\n",
        ACCESS,
    ),
    case(
        "src/t.ts",
        "export const r = router({ remove: protectedProcedure.mutation(run) })\n",
        "export const r = router({ remove: publicProcedure.mutation(run) })\n",
        ACCESS,
    ),
    case(
        "r.go",
        "func a() {\n\tr.GET(\"/a\", requireAuth(), show)\n}\n",
        "func a() {\n\tr.GET(\"/a\", show)\n}\n",
        ACCESS,
    ),
    case(
        "src/S.java",
        "class S {\n    @PreAuthorize(\"hasRole('ADMIN')\")\n    @GetMapping(\"/a\")\n    public String all() { return a; }\n}\n",
        "class S {\n    @GetMapping(\"/a\")\n    public String all() { return a; }\n}\n",
        ACCESS,
    ),
    case(
        "src/T.java",
        "class T { void a() { h.requestMatchers(\"/admin/**\").hasRole(\"ADMIN\"); } }\n",
        "class T { void a() { h.requestMatchers(\"/admin/**\").permitAll(); } }\n",
        ACCESS,
    ),
    case(
        "src/S.cs",
        "public class S\n{\n    [Authorize]\n    [HttpGet]\n    public string All() { return a; }\n}\n",
        "public class S\n{\n    [AllowAnonymous]\n    [HttpGet]\n    public string All() { return a; }\n}\n",
        ACCESS,
    ),
    case(
        "routes/web.php",
        "<?php\nRoute::get('/a', [A::class, 'show'])->middleware('auth');\n",
        "<?php\nRoute::get('/a', [A::class, 'show']);\n",
        ACCESS,
    ),
    case(
        "app/a_controller.rb",
        "class AController < Base\n  before_action :authenticate_user!\n  def show; end\nend\n",
        "class AController < Base\n  def show; end\nend\n",
        ACCESS,
    ),
    case(
        "src/f.py",
        "def hook(request):\n    return run(request)\n",
        "@csrf_exempt\ndef hook(request):\n    return run(request)\n",
        PROTECTION,
    ),
    case(
        "src/g.py",
        "jwt.decode(t, k, options={'verify_signature': True})\n",
        "jwt.decode(t, k, options={'verify_signature': False})\n",
        PROTECTION,
    ),
    case(
        "src/k.ts",
        "res.cookie('a', b, { httpOnly: true })\n",
        "res.cookie('a', b, { httpOnly: false })\n",
        PROTECTION,
    ),
    case(
        "src/h.js",
        "app.use(helmet())\napp.get('/a', show)\n",
        "app.get('/a', show)\n",
        PROTECTION,
    ),
    case("src/settings.py", "DEBUG = False\n", "DEBUG = True\n", PROTECTION),
    case(
        "src/U.java",
        "class U { void a() { h.csrf(withDefaults()); } }\n",
        "class U { void a() { h.csrf(c -> c.disable()); } }\n",
        PROTECTION,
    ),
    case("src/m.py", "os.chmod(p, 0o644)\n", "os.chmod(p, 0o777)\n", MODE),
    case("m.go", "os.Chmod(p, 0644)\n", "os.Chmod(p, 0777)\n", MODE),
    case(
        "src/m.rs",
        "fn a() { Permissions::from_mode(0o600); }\n",
        "fn a() { Permissions::from_mode(0o666); }\n",
        MODE,
    ),
];

#[test]
fn what_is_weakened_is_told_once() {
    for Case { path, strong, weak, told } in CASES {
        assert_eq!(edit(path, strong, weak), [*told], "{path}\n{weak}");
    }
}

#[test]
fn what_was_weak_or_gets_stronger_is_not_told() {
    for Case { path, strong, weak, .. } in CASES {
        assert_eq!(edit(path, weak, strong), NONE, "reinforced {path}");
        let mark = if path.ends_with(".py") || path.ends_with(".rb") { "#" } else { "//" };
        let more = format!("{weak}\n{mark} more\n");
        assert_eq!(edit(path, weak, &more), NONE, "touched {path}");
    }
}

#[test]
fn moving_code_is_not_weakening_it() {
    for Case { path, strong, weak, .. } in CASES {
        let (folder, name) = path.rsplit_once('/').unwrap_or((".", path));
        let other = format!("{}/z{name}", if folder == "." { "pkg" } else { folder });
        for text in [strong, weak] {
            assert_eq!(change(&[(path, text)], &[(&other, text)]), NONE, "{path}\n{text}");
        }
        let far = format!("{}{weak}", "\n".repeat(30));
        assert_eq!(edit(path, weak, &far), NONE, "{path}");
    }
}

#[test]
fn a_new_format_is_not_a_weakening() {
    let cases = [
        (
            "a.ts",
            "f({ rejectUnauthorized: false })\n",
            "f({\n  rejectUnauthorized:\n    false,\n})\n",
        ),
        (
            "a.py",
            "import httpx\nhttpx.get(u, verify=False)\n",
            "import httpx\nhttpx.get(\n    u,\n    verify = False,\n)\n",
        ),
        (
            "b.js",
            "r.get('/a', requireAuth, show)\n",
            "r.get(\n  \"/a\",\n  requireAuth,\n  show,\n)\n",
        ),
        (
            "b.py",
            "@login_required\ndef a(r):\n    pass\n",
            "@login_required()\nasync def a(\n    r,\n):\n    pass\n",
        ),
        (
            "C.java",
            "class C {\n@PreAuthorize(\"x\") @GetMapping public A a() {}\n}\n",
            "class C {\n  @GetMapping\n  @PreAuthorize(\"x\")\n  public A a() {}\n}\n",
        ),
    ];
    for (path, before, after) in cases {
        assert_eq!(edit(path, before, after), NONE, "{path}");
    }
}

#[test]
fn a_check_that_moves_elsewhere_is_not_lost() {
    let routes = "router.get('/a', requireAuth, show)\nrouter.post('/b', requireAuth, save)\n";
    let shared = "router.use(requireAuth)\nrouter.get('/a', show)\nrouter.post('/b', save)\n";
    assert_eq!(edit("a.js", routes, shared), NONE);
    let methods = "class A {\n  @UseGuards(AuthGuard)\n  @Get()\n  all() { return 1 }\n}\n";
    let class = "@UseGuards(AuthGuard)\nclass A {\n  @Get()\n  all() { return 1 }\n}\n";
    assert_eq!(edit("a.ts", methods, class), NONE);
    let written = "@login_required\ndef a(request):\n    return 1\n";
    let inside = "def a(request):\n    require_login(request)\n    return 1\n";
    assert_eq!(edit("a.py", written, inside), NONE);
    let group = "app.MapGroup(\"/a\").MapA().RequireAuthorization();\n";
    let api = "var a = app.NewApi();\na.MapAv1()\n .RequireAuthorization();\n";
    assert_eq!(edit("P.cs", group, api), NONE);
    assert_eq!(
        edit("P.cs", group, "app.MapGroup(\"/a\").MapA();\n"),
        ["removed-access-check high"]
    );
    let go = "func a() {\n\tm.Get(\"/a\", reqOwner(), show)\n\tm.Get(\"\", reqOwner(), all)\n}\n";
    let grouped = "func a() {\n\tm.Group(\"\", func() {\n\t\tm.Get(\"/a\", show)\n\t\tm.Get(\"\", all)\n\t}, reqOwner())\n}\n";
    assert_eq!(edit("a.go", go, grouped), NONE);
    assert_eq!(edit("a.go", grouped, &grouped.replace(", reqOwner()", "")).len(), 1);
    assert_eq!(edit("a.go", go, &go.replace("\n}", "\n\tm.Get(\"\", other)\n}")), NONE);
    assert_eq!(edit("a.go", grouped, go), NONE);
    let named = "m.Get(\"/a\", webAuth.AllowBasic, show)\n";
    assert_eq!(edit("a.go", named, "m.Get(\"/a\", show)\n"), NONE);
    let nest = "class A {\n  @Get()\n  @UseGuards(AuthGuard)\n  @Roles('admin')\n  all() { return 1 }\n}\n";
    let marked = nest.replace("  @UseGuards(AuthGuard)\n", "");
    assert_eq!(edit("b.ts", nest, &marked), ["removed-access-check high"]);
    let joined = marked.replace("@Roles", "@Auth");
    assert_eq!(edit("b.ts", nest, &joined), NONE);
    let one = "app.MapGet(\"/a\", () => { return 1; }).RequireAuthorization();\n";
    assert_eq!(edit("P.cs", one, "app.MapGet(\"/a\", () => { return 1; });\n").len(), 1);
    assert_eq!(edit("P.cs", one, "Run();\n"), NONE);
    let other = [("a.js", "router.get('/a', show)\n"), ("b.js", "app.use(requireAuth)\n")];
    let told =
        change(&[("a.js", "router.get('/a', requireAuth, show)\n"), ("b.js", "x()\n")], &other);
    assert_eq!(told, ["removed-access-check medium"]);
}

#[test]
fn removing_the_code_with_its_check_is_not_a_loss() {
    let two = "@login_required\ndef a(r):\n    pass\n\n\n@login_required\ndef b(r):\n    pass\n";
    let one = "@login_required\ndef b(r):\n    pass\n";
    assert_eq!(edit("a.py", two, one), NONE);
    let changed = two.replace("@login_required\ndef a", "@permission_required('x')\ndef a");
    assert_eq!(edit("a.py", two, &changed), NONE);
}

#[test]
fn comments_texts_and_other_meanings_are_left_alone() {
    let cases = [
        ("a.py", "import requests\n# requests.get(u, verify=False)\n"),
        ("b.py", "import requests\nhelp = 'never use verify=False here'\n"),
        ("c.py", "save(form, verify=False)\n"),
        ("d.ts", "// rejectUnauthorized: false\nconst a = 'rejectUnauthorized: false'\n"),
        ("e.go", "/* InsecureSkipVerify: true */\n"),
        ("f.ts", "const chart = { origin: true }\n"),
        ("g.ts", "const cookie = { httpOnly: false }\n"),
        ("h.py", "DEBUG = True\n"),
        ("i.js", "axios.post('/a', requireAuth, body)\n"),
        ("README.md", "requests.get(u, verify=False)\n"),
    ];
    for (path, text) in cases {
        assert_eq!(change(&[], &[(path, text)]), NONE, "{path}");
    }
}

#[test]
fn examples_and_tests_are_less_serious() {
    let weak = "import requests\nrequests.get(u, verify=False)\n";
    for path in ["tests/test_a.py", "src/a_test.py", "test/a.py"] {
        assert_eq!(change(&[], &[(path, weak)]), NONE, "{path}");
    }
    for path in ["examples/a.py", "docs/a.py"] {
        assert_eq!(change(&[], &[(path, weak)]), ["unverified-certificate low"], "{path}");
    }
}

#[test]
fn sessions_make_open_cors_serious() {
    let weak = "app.use(cors({ origin: true, credentials: true }))\n";
    assert_eq!(change(&[], &[("a.js", weak)]), ["open-cors high"]);
}

#[test]
fn it_says_what_there_was_before() {
    let project = Project::with(&[("a.go", "c := tls.Config{InsecureSkipVerify: false}\n")]);
    project.write("a.go", "c := tls.Config{InsecureSkipVerify: true}\n");
    let log = log(&project);
    let text = log["runs"][0]["results"][0]["message"]["text"].as_str().unwrap();
    assert!(text.contains("Antes: «InsecureSkipVerify: false»"), "{text}");
    assert!(text.contains("Ahora: «InsecureSkipVerify: true»"), "{text}");
}

#[test]
fn a_broken_file_does_not_hide_the_others() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.py", b"import requests\nrequests.get(u, verify=False)\xff\n");
    project.write("b.js", "f({ rejectUnauthorized: false }, `\n((((");
    project.write("c.ts", "}}}}]]]] f({ rejectUnauthorized: false })");
    let log = log(&project);
    assert_eq!(log["runs"][0]["results"].as_array().unwrap().len(), 2);
    assert_eq!(support::unreviewed(&log), ["a.py"]);
}

#[test]
fn open_cors_through_the_defaults_is_told() {
    let cases = [
        (
            "a.js",
            "const cors = require('cors')\napp.use(cors({ origin: 'https://a.example' }))\n",
            "const cors = require('cors')\napp.use(cors())\n",
        ),
        (
            "a.ts",
            "import cors from 'cors'\napp.use(cors({ origin: list }))\n",
            "import cors from 'cors'\napp.use(cors({ maxAge: 9 }))\n",
        ),
        (
            "b.ts",
            "import { cors } from 'hono/cors'\napp.use(cors({ origin: 'https://a.example' }))\n",
            "import { cors } from 'hono/cors'\napp.use('/a/*', cors())\n",
        ),
        (
            "c.js",
            "const cors = require('@koa/cors')\napp.use(cors({ origin }))\n",
            "const cors = require('@koa/cors')\napp.use(cors())\n",
        ),
        ("d.js", "app.use(a)\n", "app.use(require('cors')())\n"),
        (
            "e.ts",
            "import cors from '@fastify/cors'\nawait app.register(cors, { origin: list })\n",
            "import cors from '@fastify/cors'\nawait app.register(cors)\n",
        ),
        ("f.ts", "app.enableCors({ origin: list })\n", "app.enableCors()\n"),
        (
            "g.ts",
            "app.enableCors({ origin: list })\n",
            "app.enableCors({\n  methods: ['GET'],\n})\n",
        ),
        (
            "h.ts",
            "const app = await NestFactory.create(A)\n",
            "const app = await NestFactory.create(A, { cors: true })\n",
        ),
        (
            "a.rb",
            "use Rack::Cors do\n  allow do\n    origins 'a.example'\n  end\nend\n",
            "use Rack::Cors do\n  allow do\n    origins \"*\"\n  end\nend\n",
        ),
        (
            "b.rb",
            "use Rack::Cors do\n  allow do\n    origins 'a.example'\n  end\nend\n",
            "use Rack::Cors do\n  allow do\n    origins ['*']\n  end\nend\n",
        ),
        (
            "c.rb",
            "use Rack::Cors do\n  allow do\n    origins 'a.example'\n  end\nend\n",
            "use Rack::Cors do\n  allow do\n    origins(/.*/)\n  end\nend\n",
        ),
        (
            "d.rb",
            "use Rack::Cors do\n  allow do\n    origins 'a.example'\n  end\nend\n",
            "use Rack::Cors do\n  allow do\n    origins { |_, _| true }\n  end\nend\n",
        ),
    ];
    for (path, strong, weak) in cases {
        assert_eq!(edit(path, strong, weak), [ORIGIN], "{path}: {weak}");
        assert_eq!(change(&[], &[(path, weak)]), [ORIGIN], "{path}: {weak}");
        assert_eq!(edit(path, weak, strong), NONE, "{path}: {strong}");
        assert_eq!(change(&[], &[(path, strong)]), NONE, "{path}: {strong}");
    }
}

#[test]
fn cors_that_does_not_open_by_default_is_left_alone() {
    let cases = [
        ("a.js", "import { cors } from './cors'\napp.use(cors())\n"),
        ("b.js", "app.use(cors())\n"),
        ("c.ts", "import cors from 'cors'\napp.use(cors(options))\n"),
        ("d.ts", "import cors from 'cors'\napp.use(cors({ ...options, maxAge: 9 }))\n"),
        (
            "e.ts",
            "import cors from 'cors'\napp.use(cors({ origin: (o, done) => done(null, ok(o)) }))\n",
        ),
        ("f.ts", "app.enableCors(options)\n"),
        ("g.ts", "// app.enableCors()\nconst a = 'app.enableCors()'\n"),
        ("h.ts", "class A {\n  enableCors() {\n    return 1\n  }\n}\n"),
        ("i.ts", "import cors from '@fastify/cors'\napp.register(cors, options)\n"),
        (
            "a.rb",
            "use Rack::Cors do\n  allow do\n    origins(/\\Ahttps:\\/\\/a\\.example\\z/)\n  end\nend\n",
        ),
        (
            "b.rb",
            "use Rack::Cors do\n  allow do\n    origins ENV['A']\n    resource '*', headers: :any\n  end\nend\n",
        ),
        ("c.rb", "origins '*'\n"),
    ];
    for (path, text) in cases {
        assert_eq!(change(&[], &[(path, text)]), NONE, "{path}: {text}");
    }
}
