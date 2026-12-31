import { Fragment } from 'react'

/** A name or path that is only broken where one of its parts ends, when it does not fit into a line. */
export const Name = ({ children }: { children: string }) =>
  children.split(/(?<=[._/])(?=[^._/])/).map((part, at) => (
    <Fragment key={at}>
      {at > 0 && <wbr />}
      {part}
    </Fragment>
  ))
