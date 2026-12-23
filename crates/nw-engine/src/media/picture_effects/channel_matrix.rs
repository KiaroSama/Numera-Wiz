//! Lower an encoded RGB affine matrix without changing the alpha plane.
use super::monochrome::append_channels;
use nw_domain::projects::effects::ChannelMixSettings;

pub(super) fn append(chain: &mut String, settings: ChannelMixSettings, enable: Option<&str>) {
    if settings == ChannelMixSettings::default() {
        return;
    }
    let rows = if settings.monochrome {
        [settings.red; 3]
    } else {
        [settings.red, settings.green, settings.blue]
    };
    let expressions = rows.map(|[red, green, blue, offset]| {
        format!(
            "clip(floor((({red})*r(X,Y)+({green})*g(X,Y)+({blue})*b(X,Y)+({offset})*255+5000)/10000),0,255)"
        )
    });
    append_channels(chain, expressions.each_ref().map(String::as_str), enable);
}
