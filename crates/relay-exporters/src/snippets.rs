use relay_domain::ResolvedRequest;
use relay_domain::ports::RequestExporter;

use crate::{Part, Payload, View, quoted, shell};

macro_rules! exporter {
    ($name:ident, $id:literal, $label:literal, $language:literal, $render:ident) => {
        pub struct $name;

        impl RequestExporter for $name {
            fn id(&self) -> &'static str {
                $id
            }
            fn label(&self) -> &'static str {
                $label
            }
            fn language(&self) -> &'static str {
                $language
            }
            fn export(&self, request: &ResolvedRequest) -> String {
                $render(&View::of(request))
            }
        }
    };
}

exporter!(Curl, "curl", "cURL", "shell", curl);
exporter!(Rust, "rust", "Rust (reqwest)", "rust", rust);
exporter!(JavaHttpClient, "java", "Java HttpClient", "java", java);
exporter!(SpringWebClient, "spring", "Spring WebClient", "java", spring);
exporter!(Fetch, "fetch", "JavaScript Fetch", "javascript", fetch);
exporter!(Axios, "axios", "Axios", "javascript", axios);
exporter!(PythonRequests, "python", "Python requests", "python", python);
exporter!(Go, "go", "Go", "go", go);

fn curl(view: &View) -> String {
    let mut parts = Vec::new();
    let implied = match view.payload {
        Payload::None => "GET",
        _ => "POST",
    };
    let mut first = String::from("curl");
    if view.method != implied {
        first.push_str(&format!(" -X {}", view.method));
    }
    first.push_str(&format!(" {}", shell(&view.url)));
    parts.push(first);
    for (name, value) in &view.headers {
        // curl adds this one itself for `--data-urlencode`.
        if matches!(view.payload, Payload::Form(_)) && name.eq_ignore_ascii_case("content-type") {
            continue;
        }
        parts.push(format!("-H {}", shell(&format!("{name}: {value}"))));
    }
    match &view.payload {
        Payload::None => {}
        Payload::Text(text) => parts.push(format!("--data-raw {}", shell(text))),
        Payload::Binary(size) => {
            parts.push(format!("--data-binary @body.bin  # {size} bytes of binary data"))
        }
        Payload::Form(fields) => {
            for (key, value) in fields {
                parts.push(format!("--data-urlencode {}", shell(&format!("{key}={value}"))));
            }
        }
        Payload::Multipart(fields) => {
            for (name, part) in fields {
                match part {
                    Part::Text(text) => {
                        parts.push(format!("-F {}", shell(&format!("{name}={text}"))))
                    }
                    Part::File(path) => {
                        parts.push(format!("-F {}", shell(&format!("{name}=@{path}"))))
                    }
                }
            }
        }
        Payload::File(path) => parts.push(format!("--data-binary {}", shell(&format!("@{path}")))),
    }
    parts.join(" \\\n  ")
}

fn rust(view: &View) -> String {
    let mut out = String::from(
        "use reqwest::Client;\n\n#[tokio::main]\nasync fn main() -> Result<(), Box<dyn std::error::Error>> {\n",
    );
    out.push_str("    let client = Client::new();\n");
    if let Payload::Multipart(fields) = &view.payload {
        out.push_str("    let form = reqwest::multipart::Form::new()");
        for (name, part) in fields {
            match part {
                Part::Text(text) => {
                    out.push_str(&format!("\n        .text({}, {})", quoted(name), quoted(text)))
                }
                Part::File(path) => out.push_str(&format!(
                    "\n        .file({}, {}).await?",
                    quoted(name),
                    quoted(path)
                )),
            }
        }
        out.push_str(";\n");
    }
    out.push_str(&format!(
        "    let response = client\n        .request(reqwest::Method::from_bytes(b{})?, {})\n",
        quoted(&view.method),
        quoted(&view.url)
    ));
    for (name, value) in &view.headers {
        out.push_str(&format!("        .header({}, {})\n", quoted(name), quoted(value)));
    }
    match &view.payload {
        Payload::None => {}
        Payload::Text(text) => out.push_str(&format!("        .body({})\n", quoted(text))),
        Payload::Binary(_) => out.push_str("        .body(std::fs::read(\"body.bin\")?)\n"),
        Payload::Form(fields) => {
            out.push_str(&format!("        .body({})\n", quoted(&View::form_encoded(fields))))
        }
        Payload::Multipart(_) => out.push_str("        .multipart(form)\n"),
        Payload::File(path) => {
            out.push_str(&format!("        .body(tokio::fs::read({}).await?)\n", quoted(path)))
        }
    }
    out.push_str("        .send()\n        .await?;\n\n");
    out.push_str("    println!(\"{}\", response.status());\n    println!(\"{}\", response.text().await?);\n    Ok(())\n}\n");
    out
}

fn java_body(view: &View) -> String {
    match &view.payload {
        Payload::None => "HttpRequest.BodyPublishers.noBody()".into(),
        Payload::Text(text) => format!("HttpRequest.BodyPublishers.ofString({})", quoted(text)),
        Payload::Form(fields) => {
            format!("HttpRequest.BodyPublishers.ofString({})", quoted(&View::form_encoded(fields)))
        }
        Payload::File(path) => format!("HttpRequest.BodyPublishers.ofFile(Path.of({}))", quoted(path)),
        Payload::Binary(_) => "HttpRequest.BodyPublishers.ofFile(Path.of(\"body.bin\"))".into(),
        Payload::Multipart(_) => {
            "HttpRequest.BodyPublishers.noBody() /* multipart: build the body with a multipart library */".into()
        }
    }
}

fn java(view: &View) -> String {
    let mut out = String::from(
        "import java.net.URI;\nimport java.net.http.HttpClient;\nimport java.net.http.HttpRequest;\nimport java.net.http.HttpResponse;\nimport java.nio.file.Path;\n\n",
    );
    out.push_str("HttpClient client = HttpClient.newHttpClient();\n");
    out.push_str(&format!(
        "HttpRequest request = HttpRequest.newBuilder()\n    .uri(URI.create({}))\n",
        quoted(&view.url)
    ));
    for (name, value) in &view.headers {
        out.push_str(&format!("    .header({}, {})\n", quoted(name), quoted(value)));
    }
    out.push_str(&format!(
        "    .method({}, {})\n    .build();\n\n",
        quoted(&view.method),
        java_body(view)
    ));
    out.push_str("HttpResponse<String> response = client.send(request, HttpResponse.BodyHandlers.ofString());\n");
    out.push_str(
        "System.out.println(response.statusCode());\nSystem.out.println(response.body());\n",
    );
    out
}

fn spring(view: &View) -> String {
    let mut out = String::from(
        "import org.springframework.http.HttpMethod;\nimport org.springframework.web.reactive.function.client.WebClient;\n\n",
    );
    out.push_str("WebClient client = WebClient.create();\n");
    out.push_str(&format!(
        "String body = client.method(HttpMethod.valueOf({}))\n    .uri({})\n",
        quoted(&view.method),
        quoted(&view.url)
    ));
    for (name, value) in &view.headers {
        out.push_str(&format!("    .header({}, {})\n", quoted(name), quoted(value)));
    }
    match &view.payload {
        Payload::None => {}
        Payload::Text(text) => out.push_str(&format!("    .bodyValue({})\n", quoted(text))),
        Payload::Form(fields) => {
            out.push_str(&format!("    .bodyValue({})\n", quoted(&View::form_encoded(fields))))
        }
        Payload::File(path) => out.push_str(&format!(
            "    .bodyValue(new org.springframework.core.io.FileSystemResource({}))\n",
            quoted(path)
        )),
        Payload::Binary(_) => out.push_str(
            "    .bodyValue(new org.springframework.core.io.FileSystemResource(\"body.bin\"))\n",
        ),
        Payload::Multipart(fields) => {
            out.push_str("    .body(org.springframework.web.reactive.function.BodyInserters.fromMultipartData(parts()))\n");
            out.push_str("    // parts(): a MultipartBodyBuilder with");
            for (name, _) in fields {
                out.push_str(&format!(" {name}"));
            }
            out.push('\n');
        }
    }
    out.push_str("    .retrieve()\n    .bodyToMono(String.class)\n    .block();\n\nSystem.out.println(body);\n");
    out
}

fn js_headers(view: &View, indent: &str) -> String {
    let rows: Vec<String> = view
        .headers
        .iter()
        .map(|(name, value)| format!("{indent}  {}: {},", quoted(name), quoted(value)))
        .collect();
    format!("{{\n{}\n{indent}}}", rows.join("\n"))
}

fn js_form(fields: &[(String, Part)]) -> String {
    let mut out = String::from("const form = new FormData();\n");
    for (name, part) in fields {
        match part {
            Part::Text(text) => {
                out.push_str(&format!("form.append({}, {});\n", quoted(name), quoted(text)))
            }
            Part::File(path) => out.push_str(&format!(
                "form.append({}, fileInput.files[0]); // {path}\n",
                quoted(name)
            )),
        }
    }
    out.push('\n');
    out
}

fn js_body(view: &View) -> Option<String> {
    match &view.payload {
        Payload::None => None,
        Payload::Text(text) => Some(quoted(text)),
        Payload::Form(fields) => Some(quoted(&View::form_encoded(fields))),
        Payload::Multipart(_) => Some("form".into()),
        Payload::File(path) => Some(format!("file /* {path} */")),
        Payload::Binary(_) => Some("file /* body.bin */".into()),
    }
}

fn fetch(view: &View) -> String {
    let mut out = String::new();
    if let Payload::Multipart(fields) = &view.payload {
        out.push_str(&js_form(fields));
    }
    out.push_str(&format!(
        "const response = await fetch({}, {{\n  method: {},\n",
        quoted(&view.url),
        quoted(&view.method)
    ));
    if !view.headers.is_empty() {
        out.push_str(&format!("  headers: {},\n", js_headers(view, "  ")));
    }
    if let Some(body) = js_body(view) {
        out.push_str(&format!("  body: {body},\n"));
    }
    out.push_str("});\n\nconsole.log(response.status);\nconsole.log(await response.text());\n");
    out
}

fn axios(view: &View) -> String {
    let mut out = String::from("import axios from \"axios\";\n\n");
    if let Payload::Multipart(fields) = &view.payload {
        out.push_str(&js_form(fields));
    }
    out.push_str(&format!(
        "const response = await axios({{\n  method: {},\n  url: {},\n",
        quoted(&view.method.to_lowercase()),
        quoted(&view.url)
    ));
    if !view.headers.is_empty() {
        out.push_str(&format!("  headers: {},\n", js_headers(view, "  ")));
    }
    if let Some(body) = js_body(view) {
        out.push_str(&format!("  data: {body},\n"));
    }
    out.push_str("});\n\nconsole.log(response.status);\nconsole.log(response.data);\n");
    out
}

fn python_dict(rows: &[(String, String)]) -> String {
    let rows: Vec<String> =
        rows.iter().map(|(key, value)| format!("{}: {}", quoted(key), quoted(value))).collect();
    format!("{{{}}}", rows.join(", "))
}

fn python(view: &View) -> String {
    let mut out = String::from("import requests\n\n");
    let mut arguments = vec![quoted(&view.method), quoted(&view.url)];
    if !view.headers.is_empty() {
        let headers: Vec<(String, String)> = view
            .headers
            .iter()
            .filter(|(name, _)| {
                !(matches!(view.payload, Payload::Form(_))
                    && name.eq_ignore_ascii_case("content-type"))
            })
            .cloned()
            .collect();
        if !headers.is_empty() {
            out.push_str(&format!("headers = {}\n", python_dict(&headers)));
            arguments.push("headers=headers".into());
        }
    }
    match &view.payload {
        Payload::None => {}
        Payload::Text(text) => arguments.push(format!("data={}", quoted(text))),
        Payload::Form(fields) => arguments.push(format!("data={}", python_dict(fields))),
        Payload::File(path) => arguments.push(format!("data=open({}, \"rb\")", quoted(path))),
        Payload::Binary(_) => arguments.push("data=open(\"body.bin\", \"rb\")".into()),
        Payload::Multipart(fields) => {
            let rows: Vec<String> = fields
                .iter()
                .map(|(name, part)| match part {
                    Part::Text(text) => format!("{}: (None, {})", quoted(name), quoted(text)),
                    Part::File(path) => format!("{}: open({}, \"rb\")", quoted(name), quoted(path)),
                })
                .collect();
            out.push_str(&format!("files = {{{}}}\n", rows.join(", ")));
            arguments.push("files=files".into());
        }
    }
    out.push_str(&format!("response = requests.request({})\n\n", arguments.join(", ")));
    out.push_str("print(response.status_code)\nprint(response.text)\n");
    out
}

fn go(view: &View) -> String {
    let mut out = String::from(
        "package main\n\nimport (\n\t\"fmt\"\n\t\"io\"\n\t\"net/http\"\n\t\"os\"\n\t\"strings\"\n)\n\nfunc main() {\n",
    );
    let body = match &view.payload {
        Payload::None => "nil".to_string(),
        Payload::Text(text) => format!("strings.NewReader({})", quoted(text)),
        Payload::Form(fields) => {
            format!("strings.NewReader({})", quoted(&View::form_encoded(fields)))
        }
        Payload::File(path) => {
            out.push_str(&format!("\tfile, err := os.Open({})\n\tif err != nil {{\n\t\tpanic(err)\n\t}}\n\tdefer file.Close()\n", quoted(path)));
            "file".into()
        }
        Payload::Binary(_) => {
            out.push_str("\tfile, err := os.Open(\"body.bin\")\n\tif err != nil {\n\t\tpanic(err)\n\t}\n\tdefer file.Close()\n");
            "file".into()
        }
        Payload::Multipart(_) => {
            out.push_str(
                "\t// Multipart: write the parts with mime/multipart into a bytes.Buffer.\n",
            );
            "nil".into()
        }
    };
    out.push_str(&format!(
        "\trequest, err := http.NewRequest({}, {}, {body})\n\tif err != nil {{\n\t\tpanic(err)\n\t}}\n",
        quoted(&view.method),
        quoted(&view.url)
    ));
    for (name, value) in &view.headers {
        out.push_str(&format!("\trequest.Header.Set({}, {})\n", quoted(name), quoted(value)));
    }
    out.push_str("\n\tresponse, err := http.DefaultClient.Do(request)\n\tif err != nil {\n\t\tpanic(err)\n\t}\n\tdefer response.Body.Close()\n\n");
    out.push_str("\ttext, _ := io.ReadAll(response.Body)\n\tfmt.Println(response.Status)\n\tfmt.Println(string(text))\n\t_ = os.Stdout\n}\n");
    out
}
