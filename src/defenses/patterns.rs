use super::Weak;
use crate::weakened::Language::{self, CSharp, Go, Jvm, Php, Python, Ruby, Rust, Script};
use crate::weakened::Pattern;

pub struct Rule {
    pub weak: Weak,
    pub languages: &'static [Language],
    pub bad: Pattern,
    pub good: Option<Pattern>,
    pub needs: Option<Pattern>,
    pub by_default: bool,
    pub only_changed: bool,
}

const fn rule(weak: Weak, languages: &'static [Language], bad: &'static str) -> Rule {
    Rule {
        weak,
        languages,
        bad: Pattern::new(bad),
        good: None,
        needs: None,
        by_default: false,
        only_changed: false,
    }
}

const fn changed(
    weak: Weak,
    languages: &'static [Language],
    [bad, good]: [&'static str; 2],
    needs: Option<&'static str>,
    only_changed: bool,
) -> Rule {
    let needs = match needs {
        Some(needs) => Some(Pattern::new(needs)),
        None => None,
    };
    let good = Some(Pattern::new(good));
    Rule { weak, languages, bad: Pattern::new(bad), good, needs, by_default: false, only_changed }
}

const fn by_default(bad: &'static str, good: &'static str, needs: Option<&'static str>) -> Rule {
    let mut rule = changed(Weak::Origin, &[Script], [bad, good], needs, false);
    rule.by_default = true;
    rule
}

const WEB: &str = r"\b(requests|httpx|aiohttp|urllib3|niquests|curl_cffi|boto3|hvac|kubernetes)\b";
const ACROSS: &str = r"(?i)\b(cors|Access-Control|enableCors)";
const DEFAULT_ORIGIN: &str = r"(?i)(allow_?origins?|allowed_?origins?|origins?|origin_patterns?)['\x22]?\s*(:|=>|=|\()\s*[^\n]{0,60}";

pub static RULES: [Rule; 67] = [
    changed(
        Weak::Certificate,
        &[Script],
        [
            r"\brejectUnauthorized['\x22]?\s*[:=]\s*(false|0)\b",
            r"\brejectUnauthorized['\x22]?\s*[:=]\s*[\w.!$]+",
        ],
        None,
        false,
    ),
    changed(
        Weak::Certificate,
        &[Script],
        [
            r"\bNODE_TLS_REJECT_UNAUTHORIZED['\x22]?\]?\s*[:=]\s*['\x22]?0\b",
            r"\bNODE_TLS_REJECT_UNAUTHORIZED['\x22]?\]?\s*[:=]\s*['\x22]?1",
        ],
        None,
        false,
    ),
    changed(
        Weak::Certificate,
        &[Script],
        [r"\bstrictSSL['\x22]?\s*[:=]\s*false\b", r"\bstrictSSL['\x22]?\s*[:=]\s*[\w.!$]+"],
        None,
        false,
    ),
    rule(
        Weak::Certificate,
        &[Script],
        r"\bcheckServerIdentity\s*[:=]\s*\([^()\n]{0,60}\)\s*=>\s*(\{\s*\}|undefined|null|true)",
    ),
    changed(
        Weak::Certificate,
        &[Python],
        [r"\bverify\s*=\s*False\b", r"\bverify\s*=\s*[\w.]+"],
        Some(WEB),
        false,
    ),
    changed(
        Weak::Certificate,
        &[Python],
        [
            r"\b(verify_ssl|ssl_verify|verify_certs|validate_certs)\s*=\s*False\b",
            r"\b(verify_ssl|ssl_verify|verify_certs|validate_certs)\s*=\s*[\w.]+",
        ],
        None,
        false,
    ),
    changed(
        Weak::Certificate,
        &[Python],
        [r"\bssl\._create_unverified_context\b", r"\bssl\.create_default_context\b"],
        None,
        false,
    ),
    changed(
        Weak::Certificate,
        &[Python],
        [r"\bcheck_hostname\s*=\s*False\b", r"\bcheck_hostname\s*=\s*True\b"],
        None,
        false,
    ),
    changed(
        Weak::Certificate,
        &[Python],
        [
            r"\b(verify_mode|cert_reqs)\s*=\s*['\x22]?(ssl\.)?CERT_NONE\b",
            r"\b(verify_mode|cert_reqs)\s*=\s*['\x22]?(ssl\.)?CERT_(REQUIRED|OPTIONAL)\b",
        ],
        None,
        false,
    ),
    changed(
        Weak::Certificate,
        &[Python],
        [r"\bTCPConnector\([^()\n]{0,200}\bssl\s*=\s*False\b", r"\bssl\s*=\s*[\w.]+"],
        None,
        false,
    ),
    changed(
        Weak::Certificate,
        &[Go],
        [r"\bInsecureSkipVerify\s*[:=]\s*true\b", r"\bInsecureSkipVerify\s*[:=]\s*[\w.!]+"],
        None,
        false,
    ),
    changed(
        Weak::Certificate,
        &[Rust],
        [
            r"\bdanger_accept_invalid_(certs|hostnames)\(\s*true\s*\)",
            r"\bdanger_accept_invalid_(certs|hostnames)\([^()\n]{0,60}\)",
        ],
        None,
        false,
    ),
    changed(
        Weak::Certificate,
        &[Rust],
        [r"\bset_verify(_callback)?\(\s*(\w+::)*SslVerifyMode::NONE\b", r"\bSslVerifyMode::PEER\b"],
        None,
        false,
    ),
    rule(
        Weak::Certificate,
        &[Jvm],
        r"\b(new\s+NoopHostnameVerifier|NoopHostnameVerifier\.INSTANCE|ALLOW_ALL_HOSTNAME_VERIFIER|TrustAllStrategy(\.INSTANCE|\()|InsecureTrustManagerFactory\.INSTANCE)",
    ),
    rule(
        Weak::Certificate,
        &[Jvm],
        r"\bcheckServerTrusted\s*\([^(){}]{0,200}\)[^{};()]{0,100}(\{\s*\}|=\s*Unit\b)",
    ),
    rule(
        Weak::Certificate,
        &[Jvm],
        r"\b(setHostnameVerifier|setDefaultHostnameVerifier|hostnameVerifier)\s*[({]\s*\(?[\w\s,]{0,60}\)?\s*->\s*true\b",
    ),
    changed(
        Weak::Certificate,
        &[CSharp],
        [
            r"\bServerCertificate(Custom)?ValidationCallback\s*\+?=\s*(delegate\s*)?[^;{}]{0,160}(=>\s*true\b|\{\s*return\s+true\s*;)",
            r"\bServerCertificate(Custom)?ValidationCallback\s*\+?=\s*\w+",
        ],
        None,
        false,
    ),
    rule(Weak::Certificate, &[CSharp], r"\bDangerousAcceptAnyServerCertificateValidator\b"),
    changed(
        Weak::Certificate,
        &[Php],
        [
            r"\bCURLOPT_SSL_VERIFY(PEER|HOST)\s*(,|=>)\s*(false|0)\b",
            r"\bCURLOPT_SSL_VERIFY(PEER|HOST)\s*(,|=>)\s*(true|1|2)\b",
        ],
        None,
        false,
    ),
    changed(
        Weak::Certificate,
        &[Php],
        [
            r"['\x22]verify(_peer|_peer_name)?['\x22]\s*=>\s*false\b",
            r"['\x22]verify(_peer|_peer_name)?['\x22]\s*=>\s*[\w$>()-]+",
        ],
        None,
        false,
    ),
    rule(Weak::Certificate, &[Php], r"->withoutVerifying\(\s*\)|\bHttp::withoutVerifying\(\s*\)"),
    changed(
        Weak::Certificate,
        &[Ruby],
        [r"\bOpenSSL::SSL::VERIFY_NONE\b", r"\bOpenSSL::SSL::VERIFY_PEER\b"],
        None,
        false,
    ),
    changed(
        Weak::Certificate,
        &[Ruby],
        [
            r"\bverify_ssl\s*(:|=>|=)\s*false\b|\bssl:\s*\{\s*verify:\s*false\b",
            r"\bverify(_ssl)?\s*(:|=>|=)\s*true\b",
        ],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[Script, Python, Go, Rust, Jvm, CSharp, Php, Ruby],
        [
            r"['\x22]Access-Control-Allow-Origin['\x22]\s*(,|:|=>|\]\s*=|=)\s*['\x22]\*['\x22]",
            r"['\x22]Access-Control-Allow-Origin['\x22]\s*(,|:|=>|\]\s*=|=)\s*[^\n;]{1,60}",
        ],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[Script],
        [r"\borigin\s*:\s*(['\x22]\*['\x22]|true\b)", DEFAULT_ORIGIN],
        Some(ACROSS),
        false,
    ),
    by_default(
        r"\bcors\(\s*(\{[^{}]{0,400}\}\s*)?\)|\brequire\(\s*['\x22](@koa/)?cors['\x22]\s*\)\(\s*\)",
        r"\bcors\(\s*[^\s)][^\n]{0,60}",
        Some(r"(require\(|from\s+)['\x22](@?[a-z][\w.-]*/)?cors['\x22]"),
    ),
    by_default(
        r"\.register\(\s*(cors|fastifyCors|require\(\s*['\x22]@fastify/cors['\x22]\s*\))\s*(,\s*\{[^{}]{0,400}\}\s*)?\)",
        r"\.register\(\s*(cors|fastifyCors)\s*,[^\n]{0,60}",
        Some(r"['\x22](@fastify/cors|fastify-cors)['\x22]"),
    ),
    by_default(
        r"\.enableCors\(\s*(\{[^{}]{0,400}\}\s*)?\)",
        r"\.enableCors\(\s*[^\s)][^\n]{0,60}",
        None,
    ),
    by_default(
        r"\bNestFactory\.create\b[^;{}]{0,200}\{[^;{}]{0,200}\bcors\s*:\s*true\b",
        r"\bcors\s*:\s*[^\n]{1,60}",
        None,
    ),
    changed(
        Weak::Origin,
        &[Python],
        [r"\ballow_origins\s*=\s*\[\s*['\x22]\*['\x22]", DEFAULT_ORIGIN],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[Python],
        [
            r"\bCORS_(ALLOW_ALL_ORIGINS|ORIGIN_ALLOW_ALL)\s*=\s*True\b",
            r"\bCORS_(ALLOW_ALL_ORIGINS|ORIGIN_ALLOW_ALL)\s*=\s*\w+|\bCORS_(ALLOWED_ORIGINS|ORIGIN_WHITELIST)\s*=[^\n]{0,60}",
        ],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[Python],
        [r"\bCORS\(\s*\w+\s*\)", r"\bCORS\(\s*\w+\s*,[^\n]{0,60}"],
        Some(r"\bflask_cors\b"),
        false,
    ),
    changed(
        Weak::Origin,
        &[Python],
        [r"\b(CORS_ORIGINS|origins)\s*[=:]\s*(\[\s*)?['\x22]\*['\x22]", DEFAULT_ORIGIN],
        Some(r"\bflask_cors\b"),
        false,
    ),
    changed(
        Weak::Origin,
        &[Go],
        [
            r"\bAllowAllOrigins\s*[:=]\s*true\b|\bcors\.(Default|AllowAll)\(\s*\)",
            r"\bAllow(ed)?Origins\s*[:=][^\n]{0,60}|\bAllowAllOrigins\s*[:=]\s*false",
        ],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[Go],
        [
            r"\bAllow(ed)?Origins\s*[:=]\s*\[\]string\{\s*['\x22]\*['\x22]",
            r"\bAllow(ed)?Origins\s*[:=][^\n]{0,60}",
        ],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[Rust],
        [
            r"\b(CorsLayer|Cors)::(very_)?permissive\(\s*\)",
            r"\b(CorsLayer::new|Cors::default)\(\s*\)",
        ],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[Rust],
        [
            r"\ballow_origin\(\s*((\w+::)*Any|AllowOrigin::(any|mirror_request)\(\s*\))\s*\)|\ballow_any_origin\(\s*\)",
            r"\ballow(ed)?_origin\([^\n]{0,60}",
        ],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[Jvm],
        [
            r"@CrossOrigin\s*(\(\s*\)|\(\s*((origins|value|originPatterns)\s*=\s*)?[\[{]?\s*['\x22]\*['\x22][^)\n]{0,60}\)|$)",
            r"@CrossOrigin\s*\([^)\n]{1,80}\)",
        ],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[Jvm],
        [
            r"\b(allowedOrigins|allowedOriginPatterns|addAllowedOrigin|addAllowedOriginPattern)\(\s*['\x22]\*['\x22]\s*\)|\banyHost\(\s*\)",
            r"\b(allowedOrigins|allowedOriginPatterns|addAllowedOrigin|addAllowedOriginPattern|allowHost)\([^\n]{0,60}",
        ],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[CSharp],
        [
            r"\bAllowAnyOrigin\(\s*\)|\bSetIsOriginAllowed\(\s*\(?\w*\)?\s*=>\s*true\b",
            r"\b(WithOrigins|SetIsOriginAllowed)\([^\n]{0,60}",
        ],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[Php],
        [
            r"['\x22]allowed_origins['\x22]\s*=>\s*\[\s*['\x22]\*['\x22]",
            r"['\x22]allowed_origins['\x22]\s*=>[^\n]{0,60}",
        ],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[Php],
        [
            r"\bheader\(\s*['\x22]Access-Control-Allow-Origin:\s*\*",
            r"\bheader\(\s*['\x22]Access-Control-Allow-Origin:[^\n]{0,60}",
        ],
        None,
        false,
    ),
    changed(
        Weak::Origin,
        &[Ruby],
        [
            r"\borigins\s*\(?\s*(\[?\s*['\x22]\*['\x22]|%w[\[(]\s*\*|(/|%r\{)(\\A|\^)?\.\*(\\z|\$)?(/|\}))|\borigins\s*(do\b|\{)\s*(\|[^|\n]*\|)?\s*true\b",
            r"\borigins\b[^\n]{0,60}",
        ],
        Some(r"\bRack::Cors\b"),
        false,
    ),
    rule(Weak::Forgery, &[Python], r"@csrf_exempt\b|\bcsrf_exempt\("),
    changed(
        Weak::Forgery,
        &[Python],
        [
            r"\bWTF_CSRF_ENABLED['\x22]?\]?\s*=\s*False\b",
            r"\bWTF_CSRF_ENABLED['\x22]?\]?\s*=\s*True\b",
        ],
        None,
        false,
    ),
    changed(
        Weak::Forgery,
        &[Jvm],
        [
            r"\bcsrf\(\s*\)\s*\.\s*disable\(|\bcsrf\s*[({][^;{}]{0,60}(\bdisable\(\s*\)|::disable\b)",
            r"\bcsrf\s*[({][^\n]{0,60}",
        ],
        None,
        false,
    ),
    changed(
        Weak::Forgery,
        &[Ruby],
        [
            r"\bskip_before_action\s*\(?\s*:verify_authenticity_token\b|\bskip_forgery_protection\b",
            r"\bprotect_from_forgery\b[^\n]{0,40}",
        ],
        None,
        false,
    ),
    changed(
        Weak::Forgery,
        &[CSharp],
        [
            r"\[\s*IgnoreAntiforgeryToken\b|\bDisableAntiforgery\(",
            r"\[\s*(Auto)?ValidateAntiForgeryToken\b",
        ],
        None,
        false,
    ),
    changed(
        Weak::Signature,
        &[Python],
        [
            r"['\x22]verify_signature['\x22]\s*:\s*False\b",
            r"['\x22]verify_signature['\x22]\s*:\s*True\b",
        ],
        None,
        false,
    ),
    changed(
        Weak::Signature,
        &[Script, Python, Ruby],
        [
            r"\balgorithms?['\x22]?\s*[:=]\s*\[?\s*['\x22]none['\x22]",
            r"\balgorithms?['\x22]?\s*[:=]\s*\[?\s*['\x22]\w+['\x22]",
        ],
        None,
        false,
    ),
    changed(
        Weak::Signature,
        &[Go],
        [r"\bParseUnverified\(", r"\bParse(WithClaims)?\("],
        None,
        false,
    ),
    rule(Weak::Signature, &[Go], r"\bUnsafeAllowNoneSignatureType\b"),
    changed(
        Weak::Signature,
        &[CSharp],
        [
            r"\b(ValidateIssuerSigningKey|RequireSignedTokens|ValidateLifetime)\s*=\s*false\b",
            r"\b(ValidateIssuerSigningKey|RequireSignedTokens|ValidateLifetime)\s*=\s*true\b",
        ],
        None,
        true,
    ),
    changed(
        Weak::Cookie,
        &[Script],
        [
            r"\b(httpOnly|secure)['\x22]?\s*:\s*false\b",
            r"\b(httpOnly|secure)['\x22]?\s*:\s*[^,\s}][^,\n}]{0,60}",
        ],
        None,
        true,
    ),
    changed(
        Weak::Cookie,
        &[Python],
        [
            r"\b(SESSION|CSRF)_COOKIE_(SECURE|HTTPONLY)\s*=\s*False\b|\b(httponly|secure)\s*=\s*False\b",
            r"\b(SESSION|CSRF)_COOKIE_(SECURE|HTTPONLY)\s*=\s*[^\n]{1,40}|\b(httponly|secure)\s*=\s*[\w.]+",
        ],
        None,
        true,
    ),
    changed(
        Weak::Cookie,
        &[Go, CSharp],
        [r"\b(HttpOnly|Secure)\s*[:=]\s*false\b", r"\b(HttpOnly|Secure)\s*[:=]\s*[\w.!]+"],
        None,
        true,
    ),
    changed(
        Weak::Cookie,
        &[Php],
        [
            r"['\x22](http_only|secure|cookie_httponly|cookie_secure)['\x22]\s*=>\s*false\b",
            r"['\x22](http_only|secure|cookie_httponly|cookie_secure)['\x22]\s*=>\s*[^\n]{1,40}",
        ],
        None,
        true,
    ),
    changed(
        Weak::Cookie,
        &[Jvm],
        [
            r"\b(setHttpOnly|setSecure|httpOnly|secure)\(\s*false\s*\)",
            r"\b(setHttpOnly|setSecure|httpOnly|secure)\([^)\n]{1,40}\)",
        ],
        None,
        true,
    ),
    changed(
        Weak::Cookie,
        &[Ruby],
        [r"\b(httponly|secure):\s*false\b", r"\b(httponly|secure):\s*[^,\n]{1,40}"],
        None,
        true,
    ),
    changed(
        Weak::Transport,
        &[Python],
        [r"\bSECURE_SSL_REDIRECT\s*=\s*False\b", r"\bSECURE_SSL_REDIRECT\s*=\s*[^\n]{1,40}"],
        None,
        true,
    ),
    changed(
        Weak::Transport,
        &[Ruby],
        [r"\bconfig\.force_ssl\s*=\s*false\b", r"\bconfig\.force_ssl\s*=\s*[^\n]{1,40}"],
        None,
        true,
    ),
    changed(
        Weak::Debug,
        &[Python],
        [r"\bDEBUG\s*=\s*True\b", r"\bDEBUG\s*=\s*[^\n]{1,40}"],
        None,
        true,
    ),
    changed(
        Weak::Headers,
        &[Script],
        [
            r"\b(contentSecurityPolicy|frameguard|hsts)\s*:\s*false\b",
            r"\b(contentSecurityPolicy|frameguard|hsts)\s*:\s*[^\n]{1,40}",
        ],
        Some(r"\bhelmet\b"),
        true,
    ),
    changed(
        Weak::Mode,
        &[Python],
        [
            r"\bchmod\([^()\n]{1,120}(,|mode\s*=)\s*0o?(777|666)\s*\)",
            r"\bchmod\([^()\n]{1,120}(,|mode\s*=)\s*0o?\d+\s*\)",
        ],
        None,
        false,
    ),
    changed(
        Weak::Mode,
        &[Script, Php, Ruby],
        [
            r"\bchmod(Sync)?\([^()\n]{0,120}\b0o?(777|666)\b",
            r"\bchmod(Sync)?\([^()\n]{0,120}\b0o?\d+\b",
        ],
        None,
        false,
    ),
    changed(
        Weak::Mode,
        &[Go],
        [
            r"\bChmod\([^()\n]{0,120},\s*(\w+\.FileMode\()?0o?(777|666)\b",
            r"\bChmod\([^()\n]{0,120},\s*(\w+\.FileMode\()?0o?\d+\b",
        ],
        None,
        false,
    ),
    changed(
        Weak::Mode,
        &[Rust],
        [r"\b(from_mode|set_mode)\(\s*0o(777|666)\s*\)", r"\b(from_mode|set_mode)\(\s*0o\d+\s*\)"],
        None,
        false,
    ),
];
