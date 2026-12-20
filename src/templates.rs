use anyhow::{Context, Result, ensure};
use minijinja::{Environment, UndefinedBehavior, context};

use crate::config::Config;

pub struct Templates {
    html: String,
    text: String,
    pages: Environment<'static>,
}

#[derive(Clone, Copy)]
pub enum Page {
    Confirm,
    Unsubscribe,
    Confirmed,
    AlreadyConfirmed,
    Unsubscribed,
    AlreadyUnsubscribed,
    ExpiredLink,
    InvalidLink,
    MalformedLink,
}

impl Page {
    fn template_name(self) -> &'static str {
        match self {
            Self::Confirm => "confirm.html",
            Self::Unsubscribe => "unsubscribe.html",
            Self::Confirmed | Self::AlreadyConfirmed => "confirmed.html",
            Self::Unsubscribed | Self::AlreadyUnsubscribed => "unsubscribed.html",
            Self::ExpiredLink | Self::InvalidLink | Self::MalformedLink => "invalid-link.html",
        }
    }
}

pub struct Rendered {
    pub html: String,
    pub text: String,
}

impl Templates {
    pub fn load(config: &Config) -> Result<Self> {
        let mut pages = Environment::new();
        pages.set_undefined_behavior(UndefinedBehavior::Strict);
        for name in [
            "page.html",
            "confirm.html",
            "unsubscribe.html",
            "confirmed.html",
            "unsubscribed.html",
            "invalid-link.html",
        ] {
            let source = std::fs::read_to_string(config.page_template_dir.join(name))
                .with_context(|| format!("Cannot read {name} in PAGE_TEMPLATE_DIR"))?;
            pages
                .add_template_owned(name, source)
                .with_context(|| format!("Invalid page template: {name}"))?;
        }
        let result = Self {
            html: std::fs::read_to_string(&config.template_html)
                .context("Cannot read CONFIRMATION_TEMPLATE_HTML")?,
            text: std::fs::read_to_string(&config.template_text)
                .context("Cannot read CONFIRMATION_TEMPLATE_TEXT")?,
            pages,
        };
        let sentinel = "https://example.test/confirm?token=TEMPLATE_VALIDATION_TOKEN";
        let rendered = result.render(config, sentinel)?;
        ensure!(
            rendered.html.contains("TEMPLATE_VALIDATION_TOKEN")
                && rendered.text.contains("TEMPLATE_VALIDATION_TOKEN"),
            "Both confirmation templates must include confirmation_url"
        );
        // Render every page state at startup, including both conditional result
        // branches, so broken custom templates fail check-config and startup.
        let token = "TEMPLATE_VALIDATION_TOKEN";
        for page in [
            Page::Confirm,
            Page::Unsubscribe,
            Page::Confirmed,
            Page::AlreadyConfirmed,
            Page::Unsubscribed,
            Page::AlreadyUnsubscribed,
            Page::ExpiredLink,
            Page::InvalidLink,
            Page::MalformedLink,
        ] {
            let rendered = result.render_page(config, page, Some(token))?;
            if matches!(page, Page::Confirm | Page::Unsubscribe) {
                ensure!(
                    rendered.contains(token),
                    "{} must include token in its form",
                    page.template_name()
                );
            }
        }
        Ok(result)
    }

    pub fn render_page(&self, config: &Config, page: Page, token: Option<&str>) -> Result<String> {
        self.pages
            .get_template(page.template_name())?
            .render(context!(
                site_name => config.site_name,
                website_url => config.website_url.as_str(),
                token => token,
                already_confirmed => matches!(page, Page::AlreadyConfirmed),
                already_unsubscribed => matches!(page, Page::AlreadyUnsubscribed),
                expired => matches!(page, Page::ExpiredLink),
                malformed => matches!(page, Page::MalformedLink),
            ))
            .with_context(|| format!("Cannot render page template: {}", page.template_name()))
    }

    pub fn render(&self, config: &Config, confirmation_url: &str) -> Result<Rendered> {
        let mut env = Environment::new();
        env.set_undefined_behavior(UndefinedBehavior::Strict);
        env.add_template("confirmation.html", &self.html)
            .context("Invalid HTML template")?;
        env.add_template("confirmation.txt", &self.text)
            .context("Invalid text template")?;
        for name in ["confirmation.html", "confirmation.txt"] {
            for variable in env.get_template(name)?.undeclared_variables(false) {
                ensure!(
                    [
                        "site_name",
                        "website_url",
                        "confirmation_url",
                        "expires_in_hours"
                    ]
                    .contains(&variable.as_str()),
                    "Unknown template variable: {variable}"
                );
            }
        }
        let values = context!(
            site_name => config.site_name,
            website_url => config.website_url.as_str(),
            confirmation_url => confirmation_url,
            expires_in_hours => config.confirmation_ttl_hours,
        );
        Ok(Rendered {
            html: env
                .get_template("confirmation.html")?
                .render(&values)
                .context("Cannot render HTML template")?,
            text: env
                .get_template("confirmation.txt")?
                .render(&values)
                .context("Cannot render text template")?,
        })
    }
}
