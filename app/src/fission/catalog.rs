//! Pinned downloads. Meta publishes separate encoder and separator checkpoints per model.
use super::{Asset, Spec};

pub const CODE: Asset = Asset {
    url: concat!("https://codeload.github.com/facebookresearch/stem-fission/zip/", "68b464ecb92f6d6b60747e52a46279b77e401db5",),
    sha: "41060c5819aa4d823958127f5e4199b481ca1b079464b0426414fd2e270dc78a",
    bytes: 38859,
};

pub const MODELS: &[Spec] = &[
    Spec {
        id: "fission-small",
        name: "Stem Fission Small",
        model: "v1-Small",
        files: &[
            Asset {
                url: concat!(
                    "https://huggingface.co/facebook/stem-fission/resolve/ae009a93ae9a4eeecc05568b55ce9f13056ca335/",
                    "stem-fission-v1-Small-encoder-da2aaa09.pt",
                ),
                sha: "da2aaa09c546e89a4cb7329797e0dc8c7430befb42652e62fe184f6b71b3ceee",
                bytes: 1_612_655_987,
            },
            Asset {
                url: concat!(
                    "https://huggingface.co/facebook/stem-fission/resolve/ae009a93ae9a4eeecc05568b55ce9f13056ca335/",
                    "stem-fission-v1-Small-separator-967e9642.pt",
                ),
                sha: "967e9642af28005e741453542be00846cccb0dbd58bff67c0164514f60ebcef3",
                bytes: 161_745_483,
            },
        ],
    },
    Spec {
        id: "fission-large",
        name: "Stem Fission Large",
        model: "v1-Large",
        files: &[
            Asset {
                url: concat!(
                    "https://huggingface.co/facebook/stem-fission/resolve/ae009a93ae9a4eeecc05568b55ce9f13056ca335/",
                    "stem-fission-v1-Large-bass-ebeedc44.pt",
                ),
                sha: "ebeedc44bbda1b64a4640c20b218326ae4bb34ce2ac99e070b604f1d72b54f5d",
                bytes: 259_293_690,
            },
            Asset {
                url: concat!(
                    "https://huggingface.co/facebook/stem-fission/resolve/ae009a93ae9a4eeecc05568b55ce9f13056ca335/",
                    "stem-fission-v1-Large-drums-d6cba0a7.pt",
                ),
                sha: "d6cba0a7d0a549e09a0ade99a0e9678b76b4d3e05b6840b868324fe23a35fac2",
                bytes: 259_293_975,
            },
            Asset {
                url: concat!(
                    "https://huggingface.co/facebook/stem-fission/resolve/ae009a93ae9a4eeecc05568b55ce9f13056ca335/",
                    "stem-fission-v1-Large-encoder-8045edcd.pt",
                ),
                sha: "8045edcdb23bb2c459b9a8ffc6d4654a3938d0bc255d7e64f1b551ba56318269",
                bytes: 3_358_700_595,
            },
            Asset {
                url: concat!(
                    "https://huggingface.co/facebook/stem-fission/resolve/ae009a93ae9a4eeecc05568b55ce9f13056ca335/",
                    "stem-fission-v1-Large-vocals-9b7b98a7.pt",
                ),
                sha: "9b7b98a72ad7f755ece33f4487fbeaedb1675a5706ea5548097a0d4332ce6331",
                bytes: 259_305_076,
            },
        ],
    },
    Spec {
        id: "dereverb",
        name: "Stem Fission Dereverb",
        model: "dereverb-v1-Large",
        files: &[
            Asset {
                url: concat!(
                    "https://huggingface.co/facebook/stem-fission/resolve/ae009a93ae9a4eeecc05568b55ce9f13056ca335/",
                    "stem-fission-dereverb-v1-Large-encoder-1b0c2502.pt",
                ),
                sha: "1b0c2502a00881cf2d9448030fd36070159c257a52eabc74890b93ddbfa0e8eb",
                bytes: 3_358_700_595,
            },
            Asset {
                url: concat!(
                    "https://huggingface.co/facebook/stem-fission/resolve/ae009a93ae9a4eeecc05568b55ce9f13056ca335/",
                    "stem-fission-dereverb-v1-Large-separator-c089cc9b.pt",
                ),
                sha: "c089cc9b9369fda43719edb570abfd07ae90e8e97d4683e08dae66e0d6cf6528",
                bytes: 275_979_659,
            },
        ],
    },
];

pub fn uv() -> Option<Asset> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some(Asset {
            url: concat!(
                "https://files.pythonhosted.org/packages/12/4d/163fe746b97bd1129627e8b1f943e17583ddc143eaab532d56a799a9ba5a/",
                "uv-0.11.14-py3-none-manylinux_2_17_x86_64.manylinux2014_x86_64.whl",
            ),
            sha: "379e64b236cf55f762a8308d7efe4365d5296ba29f3a4868761bc45b4e915a71",
            bytes: 24_718_523,
        }),
        ("linux", "aarch64") => Some(Asset {
            url: concat!(
                "https://files.pythonhosted.org/packages/19/fb/7a3673494a0cf70267559166398f9c50c4925ff20122f99a28d6c5a80d83/",
                "uv-0.11.14-py3-none-manylinux_2_28_aarch64.whl",
            ),
            sha: "29c12a562441fc2d604e6920c558cacce74a55f889468708683a79b35a6e18a1",
            bytes: 23_454_821,
        }),
        ("windows", "x86_64") => Some(Asset {
            url: concat!(
                "https://files.pythonhosted.org/packages/94/5d/f8905f9af5cd46af2a688b2246dbb5a4d95b8557eeffd7f241e037659d9e/",
                "uv-0.11.14-py3-none-win_amd64.whl",
            ),
            sha: "f0a8b58b38e984241bca5d7a5a47bf9ffe1ca2ab392a640887db8a04c4a9ec95",
            bytes: 25_175_590,
        }),
        ("macos", "aarch64") => Some(Asset {
            url: concat!(
                "https://files.pythonhosted.org/packages/f7/ad/95fbd15b23f26f36d0cfb0ddf159b9602a1b1c0feced60a7f98385e919f1/",
                "uv-0.11.14-py3-none-macosx_11_0_arm64.whl",
            ),
            sha: "dcdad43d52c130e3159e84ab1844e04d819d2c4a2495a687d27f80d560a3650e",
            bytes: 21_678_307,
        }),
        _ => None,
    }
}
