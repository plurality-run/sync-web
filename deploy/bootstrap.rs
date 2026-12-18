use journal_sdk::{Config, JOURNAL};
use log::info;
use rocket::config::Config as RocketConfig;
use rocket::data::{Limits, ToByteUnit};
use rocket::http::{ContentType, Status};
use rocket::response::content::RawHtml;
use rocket::request::{FromRequest, Outcome};
use rocket::{Request, get, post, routes};
use std::io::{self, Read};
use std::net::{IpAddr, Ipv6Addr};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MICRO: f64 = 1000000.0;

const INDEX_HTML: &str = r#"<!DOCTYPE html>
<html>
    <head>
 <h2>Journal SDK Home</h2>
    </head>
    <body style="padding: 0 20px; font-family: 'Consolas'">
 <ul>
     <li><a href="/interface">Interface</a></li>
 </ul>
    </body>
</html>
"#;

const INTERFACE_HTML: &str = r#"<!DOCTYPE html>
<html>
    <head>
 <h2>Journal Interface</h2>
    </head>
    <body style="padding: 0 20px; font-family: 'Consolas'">
 <textarea id="query" rows="8" cols="128" spellcheck="false"></textarea>
 </br>
 </br>
 <button type="button" onclick="customSubmit()">Scheme</button>
 </br>
 <ul id="history">
 </ul>
 <script>
     function customSubmit() {
  let query = document.getElementById('query').value;
  fetch('', {
      method: 'POST',
      headers: { 'Content-Type': 'text/plain; charset=utf-8' },
      body: query,
  }).then(response => {
      return response.text();
  }).catch(error => {
      return "Error: uh oh, not sure what happened";
  }).then(result => {
      let history = document.getElementById('history');
      let queryItem = document.createElement('li');
      let queryText = document.createElement('span');
      let resultItem = document.createElement('li');

      queryItem.style.listStyle = "'→  '";
      queryItem.style.color = 'green';
      queryText.style.color = 'gray';
      queryText.style.whiteSpace = 'pre-wrap';
      queryText.textContent = query.slice(0, 512) + (query.length > 512 ? ' ...' : '');
      queryItem.appendChild(queryText);

      resultItem.style.listStyle = "'   '";
      resultItem.style.whiteSpace = 'pre-wrap';
      resultItem.textContent = result;

      history.prepend(resultItem);
      history.prepend(queryItem);
  })
     }
 </script>
    </body>
</html>
"#;

#[get("/")]
async fn index() -> RawHtml<String> {
    RawHtml(String::from(INDEX_HTML))
}

#[get("/interface", format = "text/html")]
async fn inform_interface() -> RawHtml<String> {
    RawHtml(String::from(INTERFACE_HTML))
}

struct SchemeContentType;

#[rocket::async_trait]
impl<'r> FromRequest<'r> for SchemeContentType {
    type Error = ();

    async fn from_request(request: &'r Request<'_>) -> Outcome<Self, Self::Error> {
        // A missing header is allowed; a malformed header is not missing.
        let mut values = request.headers().get("Content-Type");
        let Some(value) = values.next() else {
            return Outcome::Success(Self);
        };
        if values.next().is_none()
            && value.parse::<ContentType>().is_ok_and(|media| {
                media.is_plain()
                    && media.params().filter(|(name, _)| name == "charset").all(|(_, value)| {
                        value.eq_ignore_ascii_case("utf-8")
                    })
            })
        {
            Outcome::Success(Self)
        } else {
            Outcome::Error((Status::UnsupportedMediaType, ()))
        }
    }
}

#[post("/interface", data = "<query>")]
async fn evaluate_interface_scheme(_media: SchemeContentType, query: &str) -> String {
    JOURNAL.evaluate(query)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rocket::http::Header;
    use rocket::local::asynchronous::Client;

    #[rocket::async_test]
    async fn interface_requires_utf8_plain_text_when_content_type_is_present() {
        let client = Client::tracked(rocket::build().mount("/", routes![evaluate_interface_scheme]))
            .await
            .unwrap();
        for (content_type, expected) in [
            (None, Status::Ok),
            (Some("text/plain"), Status::Ok),
            (Some("Text/Plain; Charset=\"UTF-8\""), Status::Ok),
            (Some("text/plain; charset=iso-8859-1"), Status::UnsupportedMediaType),
            (Some("application/json"), Status::UnsupportedMediaType),
            (Some("application/scheme"), Status::UnsupportedMediaType),
            (Some("text/html"), Status::UnsupportedMediaType),
            (Some("text"), Status::UnsupportedMediaType),
            (Some("text/plain; charset="), Status::UnsupportedMediaType),
            (Some(""), Status::UnsupportedMediaType),
        ] {
            let mut request = client.post("/interface").body("42");
            if let Some(content_type) = content_type {
                request = request.header(Header::new("Content-Type", content_type));
            }
            let response = request.dispatch().await;
            assert_eq!(response.status(), expected, "{content_type:?}");
            if expected == Status::Ok {
                assert_eq!(response.into_string().await.as_deref(), Some("42"));
            }
        }
    }
}

pub async fn run(config: Config, prepare: impl FnOnce(&mut Config)) {
    let mut config = config;
    // Force isolated evaluator health before boot code or request service.
    let _ = &*JOURNAL;

    env_logger::init();
    prepare(&mut config);

    if &config.boot != "" {
        JOURNAL.evaluate(&config.boot);
        info!("Boot evaluation completed; result omitted");
    }

    if &config.evaluate != "" {
        let query = if &config.evaluate == "-" {
            let mut buffer = String::new();
            io::stdin()
                .read_to_string(&mut buffer)
                .expect("Failed to read query from stdin");
            buffer
        } else {
            config.evaluate.clone()
        };
        let result = JOURNAL.evaluate(&query);
        println!("{}", result);
        return;
    }

    let mut rocket_config = RocketConfig::default();
    rocket_config.port = config.port;
    rocket_config.address = IpAddr::V6(Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0, 0));
    rocket_config.limits = Limits::new()
        .limit("string", 64_i32.mebibytes())
        .limit("json", 64_i32.mebibytes());

    if config.step != "" {
        tokio::spawn(async move {
            let mut step = 0;
            let start = ((SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("Failed to get system time")
                .as_micros() as f64
                / (config.period * MICRO))
                .ceil()
                * (config.period * MICRO)) as u128;

            loop {
                let until = start + step * (config.period * MICRO) as u128;
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .expect("Failed to get system time")
                    .as_micros();
                if now < until {
                    tokio::time::sleep(Duration::from_micros(
                        (until - now)
                            .try_into()
                            .expect("Failed to convert duration"),
                    ))
                    .await;
                }
                JOURNAL.evaluate(&config.step);
                info!("Step ({:.6}) completed; result omitted", until as f64 / MICRO);
                step += 1;
            }
        });
    }

    let _ = rocket::build()
        .mount(
            "/",
            routes![
                index,
                inform_interface,
                evaluate_interface_scheme
            ],
        )
        .configure(rocket_config)
        .launch()
        .await;
}
