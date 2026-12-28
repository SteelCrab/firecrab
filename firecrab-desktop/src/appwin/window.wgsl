struct Layer {
    // Position and size, in pixels of this surface.
    rect: vec4<f32>,
    parent: vec4<f32>,
    mode: f32,
    linear: f32,
    clip: f32,
    padding: f32,
}

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var behind: texture_2d<f32>;
@group(0) @binding(2) var<uniform> layer: Layer;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let xy = array(vec2(-1., -1.), vec2(-1., 3.), vec2(3., -1.));
    return vec4(xy[i], 0., 1.);
}

fn pixel(img: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(img));
    let at = vec2<i32>(clamp(uv * size, vec2(0.), size - vec2(1.)));
    return textureLoad(img, at, 0);
}

@fragment
fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = position.xy - layer.rect.xy;
    if layer.clip > 0. && (any(at < vec2(0.)) || any(at >= layer.rect.zw)) {
        discard;
    }
    var color = pixel(picture, at / layer.rect.zw);
    if layer.mode == 0. {
        color.a = 1.;
    } else if layer.mode == 1. {
        color = vec4(color.rgb / max(color.a, 1./255.), color.a);
    } else if layer.mode == 3. {
        let parent = pixel(behind, (position.xy + layer.parent.xy) / layer.parent.zw);
        color = vec4(color.rgb + (1. - color.a) * parent.rgb, 1.);
    }
    if layer.linear > 0. {
        let c = color.rgb;
        let low = c / 12.92;
        let high = pow((c + vec3(0.055)) / 1.055, vec3(2.4));
        color = vec4(select(high, low, c <= vec3(.04045)), color.a);
    }
    return color;
}
